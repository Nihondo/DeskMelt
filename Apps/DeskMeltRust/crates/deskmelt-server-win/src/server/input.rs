//! Input from one client (`InputInjector` on the Mac), injected on a thread of its own so that bringing windows to the
//! front never holds up the connection.
//!
//! - Keys go through `KeyTranslator` (⌘ as Ctrl by default) and only while the target is in front; if it cannot be
//!   brought there, they are dropped.
//! - Positions are fractions of the window's visible frame, or of the display, turned into physical pixels. Presses
//!   and scrolling on a part of a window that is off the screen are dropped: Windows would put them on the screen's
//!   edge, on whatever is there (drags and releases still go there, so that nothing stays held).
//! - A display brings nothing to the front: keys and text go to the window in front, as at the computer.
//! - The IME's candidate window takes positions, but keys and the front stay with its parent's window (`focus`):
//!   bringing the candidates to the front takes the focus from the text, and the IME closes them.
//! - Text is typed as Unicode with the input method closed for the moment (S14: text sent into an open input method
//!   came out as U+FFFD).
//! - Keys and buttons still down are released when the target changes, its stream closes, or the client goes; caption
//!   hover ends too, since a local close consumes the click while its preceding pointer move reached Windows.
//! - A left-button drag that moves the window itself (the Windows title bar in the video, or an app's own draggable
//!   area) is handed over to the client: the button is released here, the window put back, `beginWindowDrag` sent,
//!   and the rest of that press dropped (`WindowDragDetector` on the Mac). Dialogs the client places over their
//!   parent move here instead (else the parent's frames still showed the dialog where it was), and their positions map
//!   onto the frame the client was last told, where it shows them while following them late.
//! - Input for a window of an app that runs as administrator goes through the elevated input helper (W-136,
//!   `State::choose_route`): Windows drops the server's own there (UIPI). So does input on a display's stream while a User
//!   Account Control prompt is up (`State::inject_on_prompt`). Both only when an administrator allowed it at the PC
//!   (`dm_win::elevated_permission`) and this connection's user agreed (`setElevatedInput`, `Consent`); the MCP helper never
//!   does.
//!   Dropping files, dragging them out and the menus stay the server's own.
//! - For windows whose client keeps the caret in view (`setCaretTracking`), the caret is read 0.1 s after text, key
//!   presses and mouse-ups, and `textCaret` sent when it moved; input during a check leads to one more afterwards.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dm_core::elevated_control::Consent;
use dm_core::keymap::{CommandKeyMapping, KeyStroke, KeyTranslator, is_tap_key};
use dm_core::transfer::Manifest;
use dm_core::user_opened_window::OperationKind;
use dm_core::window::is_window_move;
use dm_win::elevated_input::ElevatedInput;
use dm_protocol::{ControlMessage, InputEvent, MenuPathElement, MouseButton, NormalizedPoint, Rect, Scroll};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Input::KeyboardAndMouse::INPUT;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindow, WindowFromPoint};

use super::outbox::Outbox;
use super::stream::StreamTable;

use crate::log;
use crate::win::catalog::Source;
use crate::win::drag_catcher::{self, Catcher};
use crate::win::drop_source::{self, DropOutcome, PendingDrop};
use crate::win::input::{self, FocusMethod, InputSink};
use crate::win::{
    caret, display,
    menu::{MenuReader, Read},
    session_state, window,
};

/// Points (DIPs) of continuous scrolling per Windows wheel notch (120 units). Edge and Chrome move the page by 100
/// points per notch (3 lines), so a finger sliding 100 points moves their content as far; at 40 it went 2.5 times as
/// far as the finger. Apps that scroll by lines (3 lines, about 57 points) then move a little less than the finger.
const PIXELS_PER_NOTCH: f64 = 100.0;
const FOCUS_TIMEOUT: Duration = Duration::from_millis(300);
const CARET_DELAY: Duration = Duration::from_millis(100);
/// A drop is cancelled after 8 s; this leaves the wait for other input before it and the cancelling after.
const DROP_TIMEOUT: Duration = Duration::from_secs(40);
/// How often to look whether the prompt that takes the input is gone.
const PROMPT_CHECK: Duration = Duration::from_millis(150);

enum Job {
    Elements {
        stream_id: u32,
        request_id: u32,
        target: Source,
        query: dm_protocol::ElementQuery,
    },
    ElementAction {
        stream_id: u32,
        request_id: u32,
        focus: Source,
        target: Source,
        generation: u64,
        element_id: u32,
        action: dm_protocol::ElementAction,
    },
    InvalidateElements {
        stream_id: u32,
    },
    Input {
        target: Source,
        focus: Source,
        stream_id: u32,
        event: InputEvent,
    },
    Focus {
        target: Source,
        stream_id: u32,
    },
    RequestMenuBar {
        stream_id: u32,
    },
    Menu {
        stream_id: u32,
        path: Vec<MenuPathElement>,
        press: bool,
    },
    /// Starts (with the window) or stops following a stream's caret.
    TrackCaret {
        stream_id: u32,
        target: Option<usize>,
    },
    /// Drops files at a point of the stream's window or display (Phase 14-3).
    Drop {
        target: Source,
        focus: Source,
        position: NormalizedPoint,
        paths: Vec<PathBuf>,
        job_state: Arc<AtomicU8>,
        done: Sender<DropOutcome>,
    },
    /// The client's pointer left the video during a forwarded drag: asks the drag what it carries (Phase 14-4).
    ProbeDragOut {
        target: Source,
        drag_id: u32,
        position: NormalizedPoint,
    },
    /// The client dropped the files of drag `drag_id`; `deliver` gets them (None: nothing was waiting).
    RequestDragOut {
        drag_id: u32,
        deliver: Box<dyn FnOnce(Option<Vec<PathBuf>>) + Send>,
    },
    EndDragOut {
        drag_id: u32,
    },
    /// The consent to control administrator windows and prompts was given or taken back (`Consent`).
    ConsentChanged,
    ReleaseAll,
    Stop,
}

/// A drag waiting at the drag catcher for the client's drop.
struct DragOut {
    drag_id: u32,
    catcher: Catcher,
    paths: Vec<PathBuf>,
    deadline: Instant,
}

pub struct Injector {
    jobs: Sender<Job>,
    elevated: ElevatedSwitch,
    thread: Option<JoinHandle<()>>,
}

impl Injector {
    /// `label` names the connection in the log (its peer address).
    /// `operations` records the client's operations, for opening the windows they bring up (W-126).
    pub fn new(
        command: CommandKeyMapping,
        label: String,
        outbox: Outbox,
        streams: Weak<StreamTable>,
        operations: super::auto_open::Recorder,
        consent: Arc<Consent>,
    ) -> Self {
        let (jobs, receiver) = mpsc::channel();
        let elevated = ElevatedSwitch { consent: consent.clone(), jobs: jobs.clone() };
        let thread = thread::Builder::new()
            .name("input".into())
            .spawn(move || {
                let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
                let menus = MenuReader::new(command);
                let mut elements = crate::win::elements::ElementReader::new();
                let mut state = State {
                    translator: KeyTranslator::new(command),
                    label,
                    logged_modifiers: "none".into(),
                    buttons: BTreeSet::new(),
                    target: None,
                    wheel: (0.0, 0.0),
                    drag: Drag::None,
                    has_moved_pointer: false,
                    carets: HashMap::new(),
                    drag_out: None,
                    scroll_trace: ScrollTrace::default(),
                    elevated: None,
                    route: Route::Own,
                    left_behind: Vec::new(),
                    prompt_presses: 0,
                    is_refusal_logged: false,
                    outbox,
                };
                loop {
                    let next_check = state
                        .carets
                        .values()
                        .filter_map(|caret| caret.due)
                        .chain(menus.held_until())
                        .chain(state.drag_out.as_ref().map(|drag| drag.deadline))
                        // The end of a prompt is no job: without one, what was held before it would stay down.
                        .chain((state.route == Route::Prompt).then(|| Instant::now() + PROMPT_CHECK))
                        .min();
                    let job = match next_check {
                        Some(due) => receiver.recv_timeout(due.saturating_duration_since(Instant::now())),
                        None => receiver.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    };
                    let is_on_prompt = state.is_on_prompt();
                    match job {
                        Ok(Job::Input { target, event, .. }) if is_on_prompt => state.inject_on_prompt(target, event),
                        Ok(Job::Input { target, focus, stream_id, event }) => {
                            let moves_caret = matches!(
                                event,
                                InputEvent::Text { .. }
                                    | InputEvent::Key { is_down: true, .. }
                                    | InputEvent::MouseUp { .. }
                            );
                            let operation = dm_core::user_opened_window::operation_kind(&event);
                            // Recorded by `inject` right before the press goes in, once the target is in front; an
                            // input that is dropped (off the screen, the window not in front) is not an operation.
                            let mut note = || {
                                if let Some(kind) = operation {
                                    operations.note(&streams, stream_id, kind);
                                }
                            };
                            let moves_pointer = event_position(&event).is_some();
                            state.inject(target, focus, stream_id, event, &mut note);
                            if moves_pointer {
                                operations.server.controls.note_moved();
                            }
                            if moves_caret {
                                state.schedule_caret_check(stream_id);
                            }
                        }
                        Ok(Job::Focus { target, stream_id }) => {
                            menus.release();
                            state.switch_to(target);
                            if let Source::Window(hwnd) = target {
                                let hwnd = window::hwnd(hwnd);
                                let items = if menu_target(&streams, stream_id) == Some(target)
                                    && accepts_menu_input()
                                    && state.ready_for_keys(hwnd, "focus request: no key involved, menu bar not read")
                                {
                                    menus.menu_bar(hwnd)
                                } else {
                                    Vec::new()
                                };
                                input::clear_nonclient_hover(hwnd);
                                state.outbox.send(ControlMessage::MenuBar { stream_id, menus: items });
                            }
                        }
                        Ok(Job::RequestMenuBar { stream_id }) => {
                            // Read the menu bar without calling switch_to or ready_for_keys so focus never changes.
                            let items = match menu_target(&streams, stream_id) {
                                Some(Source::Window(value)) if accepts_menu_input() => {
                                    menus.menu_bar(window::hwnd(value))
                                }
                                _ => Vec::new(),
                            };
                            state.outbox.send(ControlMessage::MenuBar { stream_id, menus: items });
                        }
                        Ok(Job::Menu { stream_id, path, press }) => {
                            let target = menu_target(&streams, stream_id);
                            let mut items = Vec::new();
                            // An empty path is the client closing its menu: collapse what was opened for it, no reply.
                            let closing = !press && path.is_empty();
                            if closing {
                                menus.release();
                            } else if let Some(Source::Window(value)) = target {
                                let hwnd = window::hwnd(value);
                                if accepts_menu_input() {
                                    if press {
                                        state.switch_to(Source::Window(value));
                                        if state.ready_for_keys(hwnd, "menu item not pressed") {
                                            // Before the item is pressed: the window it opens may come first.
                                            let noted = operations.note_unsettled(&streams, stream_id, OperationKind::Key);
                                            let did_work = menus.press(hwnd, &path);
                                            operations.settle(noted, did_work);
                                            state.schedule_caret_check(stream_id);
                                        }
                                    } else {
                                        // Reading shows nothing. Only a menu the provider lists while open (WinUI) is
                                        // opened, and only because the user has it open on the client.
                                        items = match menus.read(hwnd, &path) {
                                            Read::Items(items) => items,
                                            Read::Hidden => {
                                                crate::log!("menu open (stream {stream_id}, depth {})", path.len());
                                                state.switch_to(Source::Window(value));
                                                if state.ready_for_keys(hwnd, "menu not opened") { menus.open(hwnd, &path) } else { Vec::new() }
                                            }
                                        };
                                    }
                                }
                            } else {
                                menus.release();
                            }
                            if !press && !closing {
                                state.outbox.send(ControlMessage::MenuUpdated { stream_id, path, items });
                            }
                        }
                        Ok(Job::TrackCaret { stream_id, target }) => match target {
                            Some(target) => {
                                let due = Some(Instant::now());
                                state.carets.insert(stream_id, Caret { target, sent: None, due, recheck: false });
                            }
                            None => {
                                state.carets.remove(&stream_id);
                            }
                        },
                        Ok(Job::Drop { target, focus, position, paths, job_state, done }) => {
                            if job_state
                                .compare_exchange(JOB_QUEUED, JOB_STARTED, Ordering::AcqRel, Ordering::Acquire)
                                .is_ok()
                            {
                                let _ = done.send(state.drop_files(target, focus, position, &paths));
                            } else {
                                log!("input: skipped expired drop of {} item(s)", paths.len());
                            }
                        }
                        Ok(Job::ProbeDragOut { target, drag_id, position }) => state.probe_drag_out(target, drag_id, position),
                        Ok(Job::RequestDragOut { drag_id, deliver }) => state.request_drag_out(drag_id, deliver),
                        Ok(Job::EndDragOut { drag_id }) => state.end_drag_out(drag_id),
                        Ok(Job::Elements { stream_id, request_id, target, query }) => {
                            let message = match elements.read(stream_id, target, &query) {
                                Ok(snapshot) => ControlMessage::ElementTree { request_id, snapshot },
                                Err(reason) => ControlMessage::ElementsFailed { request_id, reason },
                            };
                            state.outbox.send(message);
                        }
                        Ok(Job::ElementAction { stream_id, request_id, focus, target, generation, element_id, action }) => {
                            let error = if !accepts_menu_input() {
                                Some("The remote screen is locked or session is inactive".to_string())
                            } else {
                                match elements.lookup(stream_id, generation, element_id, target) {
                                    Ok(element) => {
                                        menus.release();
                                        state.switch_to(focus);
                                        if let Source::Window(hwnd) = focus {
                                            let _ = state.bring_to_front(window::hwnd(hwnd));
                                        }
                                        let noted = operations.note_unsettled(&streams, stream_id, OperationKind::Key);
                                        let error = crate::win::elements::perform_action(&element, &action).err();
                                        operations.settle(noted, error.is_none());
                                        error
                                    }
                                    Err(err) => Some(err),
                                }
                            };
                            state.outbox.send(ControlMessage::ElementActionResult { request_id, error });
                        }
                        Ok(Job::InvalidateElements { stream_id }) => {
                            elements.invalidate(stream_id);
                        }
                        Ok(Job::ConsentChanged) => state.set_elevated(consent.is_given()),
                        Ok(Job::ReleaseAll) => state.release_all(),
                        Ok(Job::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                        Err(RecvTimeoutError::Timeout) => {}
                    }
                    if menus.held_until().is_some_and(|until| until <= Instant::now()) {
                        menus.release();
                    }
                    state.check_carets();
                    state.check_drag_out();
                }
                state.end_drag_out_now();
                state.release_all();
                state.leave_prompt();
                drop(menus);
                if com {
                    unsafe { CoUninitialize() };
                }
            })
            .ok();
        Self { jobs, elevated, thread }
    }

    /// `event` for the stream showing `target`, whose keys go to `focus` (`Stream::focus`).
    pub fn input(&self, target: Source, focus: Source, stream_id: u32, event: InputEvent) {
        let _ = self.jobs.send(Job::Input { target, focus, stream_id, event });
    }

    /// The client's window for `target` became key.
    pub fn focus(&self, target: Source, stream_id: u32) {
        let _ = self.jobs.send(Job::Focus { target, stream_id });
    }

    /// Reads the target window's menu bar without activating or focusing it.
    pub fn request_menu_bar(&self, stream_id: u32) {
        let _ = self.jobs.send(Job::RequestMenuBar { stream_id });
    }

    pub fn menu(&self, stream_id: u32, path: Vec<MenuPathElement>, press: bool) {
        let _ = self.jobs.send(Job::Menu { stream_id, path, press });
    }

    pub fn release_all(&self) {
        let _ = self.jobs.send(Job::ReleaseAll);
    }

    /// The control of administrator windows and User Account Control prompts by this connection.
    pub fn elevated_switch(&self) -> ElevatedSwitch {
        self.elevated.clone()
    }

    /// The client's pointer left the video of `target` during a forwarded drag: the drag catcher takes the drag and
    /// the client is told what it carries (`dragOutOffer`).
    pub fn probe_drag_out(&self, target: Source, drag_id: u32, position: NormalizedPoint) {
        let _ = self.jobs.send(Job::ProbeDragOut { target, drag_id, position });
    }

    /// The client dropped the files: releases the drag over the catcher; `deliver` gets the files.
    pub fn request_drag_out(&self, drag_id: u32, deliver: Box<dyn FnOnce(Option<Vec<PathBuf>>) + Send>) {
        let _ = self.jobs.send(Job::RequestDragOut { drag_id, deliver });
    }

    /// The client's drag ended without a drop.
    pub fn end_drag_out(&self, drag_id: u32) {
        let _ = self.jobs.send(Job::EndDragOut { drag_id });
    }

    /// A handle for the file transfers, which drop what the client sent.
    pub fn dropper(&self) -> Dropper {
        Dropper { jobs: self.jobs.clone() }
    }

    /// `setCaretTracking`: follow the caret of the stream's window (displays have none), or stop.
    pub fn track_caret(&self, stream_id: u32, target: Option<Source>) {
        let target = match target {
            Some(Source::Window(hwnd)) => Some(hwnd),
            _ => None,
        };
        let _ = self.jobs.send(Job::TrackCaret { stream_id, target });
    }

    pub fn elements(&self, stream_id: u32, request_id: u32, target: Source, query: dm_protocol::ElementQuery) {
        let _ = self.jobs.send(Job::Elements { stream_id, request_id, target, query });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn element_action(
        &self,
        stream_id: u32,
        request_id: u32,
        focus: Source,
        target: Source,
        generation: u64,
        element_id: u32,
        action: dm_protocol::ElementAction,
    ) {
        let _ = self.jobs.send(Job::ElementAction {
            stream_id,
            request_id,
            focus,
            target,
            generation,
            element_id,
            action,
        });
    }

    pub fn invalidate_elements(&self, stream_id: u32) {
        let _ = self.jobs.send(Job::InvalidateElements { stream_id });
    }
}

/// The consent of this connection's user, with the input thread told of each change (W-136).
#[derive(Clone)]
pub struct ElevatedSwitch {
    consent: Arc<Consent>,
    jobs: Sender<Job>,
}

impl ElevatedSwitch {
    /// Whether the client is offered the control (`Consent::offer`).
    pub fn offer(&self, is_offered: bool) {
        if self.consent.offer(is_offered) {
            log!("elevated: no longer offered: the consent of this connection ends");
            let _ = self.jobs.send(Job::ConsentChanged);
        }
    }

    /// `setElevatedInput`; whether it is on now.
    pub fn give(&self, is_given: bool) -> bool {
        let is_given = self.consent.give(is_given);
        let _ = self.jobs.send(Job::ConsentChanged);
        is_given
    }
}

/// Asks the input thread to drop files (`Injector::dropper`). The thread does it in its turn, so that the pointer is
/// not moved by anything else meanwhile.
#[derive(Clone)]
pub struct Dropper {
    jobs: Sender<Job>,
}

const JOB_QUEUED: u8 = 0;
const JOB_STARTED: u8 = 1;
const JOB_EXPIRED: u8 = 2;
const DROP_START_GRACE: Duration = Duration::from_secs(8);

/// Outcome of asking the input thread to run a drop job.
pub enum DropResult {
    Accepted,
    Rejected,
    Pending(PendingDrop),
    Uncertain,
}

impl DropOutcome {
    fn into_result(self) -> DropResult {
        match self {
            Self::Accepted => DropResult::Accepted,
            Self::Rejected => DropResult::Rejected,
            Self::Pending(pending) => DropResult::Pending(pending),
        }
    }
}

fn await_drop_job(job_state: &AtomicU8, result: mpsc::Receiver<DropOutcome>, timeout: Duration) -> DropResult {
    match result.recv_timeout(timeout) {
        Ok(outcome) => outcome.into_result(),
        Err(RecvTimeoutError::Disconnected) => {
            if job_state.load(Ordering::Acquire) == JOB_STARTED {
                DropResult::Uncertain
            } else {
                DropResult::Rejected
            }
        }
        Err(RecvTimeoutError::Timeout) => {
            if job_state.compare_exchange(JOB_QUEUED, JOB_EXPIRED, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                DropResult::Rejected
            } else {
                match result.recv_timeout(DROP_START_GRACE) {
                    Ok(outcome) => outcome.into_result(),
                    Err(_) => DropResult::Uncertain,
                }
            }
        }
    }
}

impl Dropper {
    /// Queues the drop on the input thread and waits for it to begin and either complete or hand off while running.
    pub fn drop_files(&self, target: Source, focus: Source, position: NormalizedPoint, paths: Vec<PathBuf>) -> DropResult {
        let (done, result) = mpsc::channel();
        let job_state = Arc::new(AtomicU8::new(JOB_QUEUED));
        if self
            .jobs
            .send(Job::Drop { target, focus, position, paths, job_state: job_state.clone(), done })
            .is_err()
        {
            return DropResult::Rejected;
        }
        await_drop_job(&job_state, result, DROP_TIMEOUT)
    }
}

/// Lets go of keys and buttons on the user's desktop once Windows shows it again: the connection that held them ended, or
/// lost the control, with a prompt up. On a thread of its own, since a prompt can stay for long.
fn release_later(label: String, inputs: Vec<INPUT>) {
    if inputs.is_empty() {
        return;
    }
    let _ = thread::Builder::new().name("late release".into()).spawn(move || {
        while dm_win::desktop::is_secure_desktop_shown() {
            thread::sleep(PROMPT_CHECK);
        }
        // An administrator's window in front takes them from the helper only, if it still lets this server in.
        let elevated = ElevatedInput::default();
        if window::blocks_input(unsafe { GetForegroundWindow() }) && elevated.is_available() {
            elevated.send(&inputs);
        } else {
            send(&inputs);
        }
        log!("elevated: {label}: let go of {} keys and buttons held since before the secure desktop", inputs.len());
    });
}

/// Resolve at execution time too: queued work must not act after its stream closed.
fn menu_target(streams: &Weak<StreamTable>, stream_id: u32) -> Option<Source> {
    streams.upgrade()?.with(stream_id, |stream| stream.menu_target()).flatten()
}

fn accepts_menu_input() -> bool {
    session_state::current().accepts_input()
}

impl Drop for Injector {
    fn drop(&mut self) {
        let _ = self.jobs.send(Job::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct State {
    translator: KeyTranslator,
    /// The connection in the log lines about modifiers.
    label: String,
    /// The modifiers held as of the last log line, so that only a change is logged.
    logged_modifiers: String,
    buttons: BTreeSet<u8>,
    target: Option<Source>,
    /// Fractions of a wheel notch not sent yet, vertical and horizontal.
    wheel: (f64, f64),
    drag: Drag,
    /// Whether this thread has moved the pointer yet. Windows dropped the first absolute move (W-33).
    has_moved_pointer: bool,
    carets: HashMap<u32, Caret>,
    drag_out: Option<DragOut>,
    scroll_trace: ScrollTrace,
    /// The elevated input helper (W-136); None unless this connection's user agreed (`set_elevated`).
    elevated: Option<ElevatedInput>,
    route: Route,
    /// Releases of what was held when a prompt came up, for the user's desktop once the prompt is gone: the secure desktop
    /// has its own keys, and nothing reaches the user's meanwhile.
    left_behind: Vec<INPUT>,
    /// Keys and buttons pressed on the prompt that is up, for the log.
    prompt_presses: u32,
    /// Whether the log says already that the prompt's desktop took no input.
    is_refusal_logged: bool,
    outbox: Outbox,
}

/// Where the input of this connection goes now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    /// This process puts it in itself.
    Own,
    /// Through the elevated helper, into the user's desktop (`choose_route`).
    Helper,
    /// Through the elevated helper, to the User Account Control prompt on the secure desktop (`is_on_prompt`).
    Prompt,
}

/// One log line per scroll gesture: how evenly the events arrived and how much wheel movement went out, to tell
/// stutter on the way from the size of the steps Windows gets.
#[derive(Default)]
struct ScrollTrace {
    events: u32,
    last: Option<Instant>,
    max_gap: Duration,
    wheel_events: u32,
    wheel_units: i64,
}

impl ScrollTrace {
    fn record(&mut self, scroll: &Scroll, sent: &[(i32, bool)]) {
        let now = Instant::now();
        if let Some(last) = self.last {
            self.max_gap = self.max_gap.max(now - last);
        }
        self.last = Some(now);
        self.events += 1;
        for &(amount, _) in sent {
            self.wheel_events += 1;
            self.wheel_units += i64::from(amount);
        }
        if scroll.scroll_phase == 4 || scroll.momentum_phase == 3 {
            log!(
                "input: scroll {} events, max gap {} ms, {} wheel events, {} units",
                self.events,
                self.max_gap.as_millis(),
                self.wheel_events,
                self.wheel_units
            );
            *self = Self::default();
        }
    }
}

/// A stream whose caret the client follows.
struct Caret {
    target: usize,
    /// What the client last got (`None` before the first check).
    sent: Option<Option<caret::Caret>>,
    due: Option<Instant>,
    /// Input came while a check was due: check once more after it.
    recheck: bool,
}

/// The left button's press, for recognizing drags that move the window.
enum Drag {
    None,
    /// Down, with the window's visible frame at that moment.
    Pressed(RECT),
    /// Handed over to the client: the rest of this press is dropped.
    HandedOver,
}

impl State {
    fn schedule_caret_check(&mut self, stream_id: u32) {
        let Some(caret) = self.carets.get_mut(&stream_id) else { return };
        if caret.due.is_some() {
            caret.recheck = true;
        } else {
            caret.due = Some(Instant::now() + CARET_DELAY);
        }
    }

    /// Reads the carets whose check is due and sends those that moved.
    fn check_carets(&mut self) {
        let now = Instant::now();
        for (&stream_id, caret) in &mut self.carets {
            if caret.due.is_none_or(|due| due > now) {
                continue;
            }
            let found = caret::caret(window::hwnd(caret.target));
            caret.due = caret.recheck.then(|| now + CARET_DELAY);
            caret.recheck = false;
            if caret.sent != Some(found) {
                caret.sent = Some(found);
                self.outbox.send(ControlMessage::TextCaret {
                    stream_id,
                    rect: found.map(|found| found.rect),
                    font_size: found.and_then(|found| found.font_size),
                });
            }
        }
    }

    /// A new target lets go of everything held for the previous one.
    fn switch_to(&mut self, target: Source) {
        if self.target != Some(target) {
            self.release_all();
            self.target = Some(target);
            self.wheel = (0.0, 0.0);
        }
        self.choose_route(&[target], None);
    }

    /// Decides whether the input that follows goes through the elevated helper (W-136): when it is for a window of an app
    /// that runs as administrator, or when such a window is in front or under the pointer (a display's input goes there, and
    /// Windows does not let this process take the front from it). What is held went down through the helper keeps to it until
    /// it is up: the helper reaches every window, this process may not reach the one that is in front then.
    fn choose_route(&mut self, sources: &[Source], pointer: Option<(i32, i32)>) {
        let Some(elevated) = &self.elevated else { return };
        if self.route == Route::Prompt || (self.route == Route::Helper && self.is_holding() && elevated.is_available()) {
            return;
        }
        let windows = sources.iter().filter_map(|source| match source {
            Source::Window(hwnd) => Some(window::hwnd(*hwnd)),
            Source::Display(_) => None,
        });
        let front = std::iter::once_with(|| unsafe { GetForegroundWindow() });
        let pointed = pointer.into_iter().map(|(x, y)| unsafe { WindowFromPoint(POINT { x, y }) });
        let blocking = windows.chain(front).chain(pointed).find(|&window| window::blocks_input(window));
        let route = if blocking.is_some() && elevated.is_available() { Route::Helper } else { Route::Own };
        if route != self.route {
            self.route = route;
            match blocking {
                Some(window) if route == Route::Helper => {
                    log!("elevated: {}: input through the helper, for window 0x{:X}", self.label, window::value(window));
                }
                _ => log!("elevated: {}: input by the server itself again", self.label),
            }
        }
    }

    fn is_holding(&self) -> bool {
        self.translator.is_holding_keys() || !self.buttons.is_empty()
    }

    fn sink(&self) -> &dyn InputSink {
        match &self.elevated {
            Some(elevated) if self.route == Route::Helper => elevated,
            _ => &input::Local,
        }
    }

    /// Sends the events where `choose_route` decided.
    fn send(&self, inputs: &[INPUT]) -> u32 {
        match &self.elevated {
            // It logs its failures itself.
            Some(elevated) if self.route == Route::Helper => elevated.send(inputs),
            Some(elevated) if self.route == Route::Prompt => {
                if inputs.is_empty() || elevated.send_to_prompt(inputs) { inputs.len() as u32 } else { 0 }
            }
            _ => send(inputs),
        }
    }

    fn set_elevated(&mut self, is_enabled: bool) {
        if is_enabled == self.elevated.is_some() {
            return;
        }
        if !is_enabled {
            self.release_all();
            self.leave_prompt();
        }
        self.elevated = is_enabled.then(ElevatedInput::default);
        self.route = Route::Own;
    }

    /// Whether Windows shows its secure desktop and this connection may use it; asked for every job, since a prompt comes
    /// and goes at any time. Takes care of what is held on the way there and back. The lock screen looks the same from here:
    /// the helper refuses it.
    fn is_on_prompt(&mut self) -> bool {
        let is_shown = self
            .elevated
            .as_ref()
            .is_some_and(|elevated| dm_win::desktop::is_secure_desktop_shown() && elevated.is_available());
        match (self.route == Route::Prompt, is_shown) {
            (false, true) => {
                self.left_behind = self.take_releases();
                self.drag = Drag::None;
                self.route = Route::Prompt;
                (self.prompt_presses, self.is_refusal_logged) = (0, false);
                log!("elevated: {}: the secure desktop is up; input goes there", self.label);
            }
            (true, false) => self.leave_prompt(),
            _ => {}
        }
        is_shown
    }

    /// The prompt is gone, or no longer this connection's: lets go of what was held before it and on it, on the user's
    /// desktop.
    fn leave_prompt(&mut self) {
        if self.route != Route::Prompt {
            return;
        }
        let mut releases = std::mem::take(&mut self.left_behind);
        releases.extend(self.take_releases());
        self.route = Route::Own;
        if dm_win::desktop::is_secure_desktop_shown() {
            log!("elevated: {}: leaves the secure desktop after {} presses on it", self.label, self.prompt_presses);
            release_later(self.label.clone(), releases);
        } else {
            log!("elevated: {}: the secure desktop is gone after {} presses on it", self.label, self.prompt_presses);
            self.choose_route(&[], None);
            self.send(&releases);
        }
        self.log_modifiers("the secure desktop is left");
    }

    /// Input of a display's stream for the prompt on the secure desktop: no window to bring to the front, and Windows tells
    /// this process nothing about that desktop (the pointer, the keys down). Input of a window's stream is dropped.
    fn inject_on_prompt(&mut self, source: Source, event: InputEvent) {
        if !matches!(source, Source::Display(_)) {
            return;
        }
        let at = |position| {
            let (x, y) = point(source, position);
            input::move_to(x, y)
        };
        let is_press = matches!(
            event,
            InputEvent::MouseDown { .. } | InputEvent::Key { is_down: true, is_repeat: false, .. } | InputEvent::Text { .. }
        );
        let inputs = match event {
            InputEvent::MouseMove { position, .. } | InputEvent::MouseDrag { position, .. } => vec![at(position)],
            InputEvent::MouseDown { button, position, .. } => {
                self.buttons.insert(button as u8);
                vec![at(position), input::button(button, true)]
            }
            InputEvent::MouseUp { button, position, .. } => {
                let mut inputs = vec![at(position)];
                if self.buttons.remove(&(button as u8)) {
                    inputs.push(input::button(button, false));
                }
                inputs
            }
            InputEvent::Scroll { value } => return self.scroll(source, value),
            // No input method there.
            InputEvent::Key { key_code, .. } if is_tap_key(key_code) => return,
            InputEvent::Key { key_code, is_down, modifiers, .. } => {
                input::keys(&self.translator.key(key_code, is_down, modifiers))
            }
            InputEvent::FlagsChanged { key_code, modifiers } => {
                input::keys(&self.translator.flags_changed(key_code, modifiers))
            }
            InputEvent::Text { value } => input::text(&value),
        };
        let was_taken = self.send(&inputs) as usize == inputs.len();
        if is_press && was_taken {
            self.prompt_presses += 1;
        }
        if !was_taken && !std::mem::replace(&mut self.is_refusal_logged, true) {
            log!("elevated: {}: the secure desktop took no input: no User Account Control prompt is on it", self.label);
        }
    }

    /// Everything held, as releases to send.
    fn take_releases(&mut self) -> Vec<INPUT> {
        let mut releases = input::keys(&self.translator.release_all());
        releases.extend(std::mem::take(&mut self.buttons).into_iter().map(|button| input::button(button_from(button), false)));
        releases
    }

    fn release_all(&mut self) {
        let inputs = self.take_releases();
        if !inputs.is_empty() {
            // Keys pressed in another window are let go of with an administrator's window in front now and then.
            self.choose_route(&[], None);
        }
        self.send(&inputs);
        self.log_modifiers("release all");
        if let Some(Source::Window(hwnd)) = self.target {
            input::clear_nonclient_hover(window::hwnd(hwnd));
        }
    }

    /// Logs the modifiers this connection holds when they changed (keys are not logged: typed text could be read back from
    /// them), to tell which connection left a Ctrl down when a key arrives with one nobody meant.
    fn log_modifiers(&mut self, cause: &str) {
        let now = self.translator.held_modifier_names();
        if now != self.logged_modifiers {
            log!("input: {}: modifiers held {} -> {now} ({cause})", self.label, self.logged_modifiers);
            self.logged_modifiers = now;
        }
    }

    /// Lets go of modifiers that Windows has down and this connection does not hold, before a key or text is typed
    /// (`KeyTranslator::stray_releases`): another connection's press that was never released, or a release that was lost,
    /// would otherwise turn the next key into a shortcut (Backspace into Ctrl+Backspace, which deletes a word).
    fn release_stray_modifiers(&self, planned: &[KeyStroke]) -> Vec<KeyStroke> {
        let down = input::modifier_keys_down();
        let strays = self.translator.stray_releases(&down, planned);
        if !strays.is_empty() {
            log!(
                "input: {}: released modifiers down in Windows that this connection does not hold: {}",
                self.label,
                dm_core::keymap::modifier_names(strays.iter().map(|stroke| stroke.key))
            );
        }
        strays
    }

    /// Lets go of mouse buttons that Windows has down and this connection does not hold, before a button goes down (another
    /// connection's press that was never released, or a release that was lost): the press would be ignored as the button is
    /// down already, and its release would end a drag from the old place (`dm_core::buttons`). Not while the drag catcher or a
    /// drop holds the left button on purpose.
    fn release_stray_buttons(&self) {
        if self.drag_out.is_some() {
            return;
        }
        let strays = dm_core::buttons::stray_buttons(&input::mouse_buttons_down(), &self.buttons);
        if strays.is_empty() {
            return;
        }
        log!(
            "input: {}: released mouse buttons down in Windows that this connection does not hold: {}",
            self.label,
            dm_core::buttons::button_names(&strays)
        );
        let inputs: Vec<_> = strays.iter().map(|&button| input::button(button_from(button), false)).collect();
        self.send(&inputs);
    }

    /// Sends the strokes for a key going down, after the stray modifiers' releases.
    fn send_key_down(&mut self, strokes: Vec<KeyStroke>, cause: &str) {
        let mut all = self.release_stray_modifiers(&strokes);
        all.extend(strokes);
        self.send(&input::keys(&all));
        self.log_modifiers(cause);
    }

    fn bring_to_front(&self, target: HWND) -> bool {
        for method in [FocusMethod::Plain, FocusMethod::AltTap, FocusMethod::AttachThread] {
            if let Some(elapsed) = self.sink().bring_to_front(target, method, FOCUS_TIMEOUT) {
                log!(
                    "input: 0x{:X} in front with {method:?} after {:.1} ms",
                    window::value(target),
                    elapsed.as_secs_f64() * 1000.0
                );
                return true;
            }
        }
        false
    }

    /// `note` records the event as the client's operation (W-126): called once the target is in front, right before a
    /// press, a key or text goes in, and not when the input is dropped.
    fn inject(&mut self, source: Source, focus: Source, stream_id: u32, event: InputEvent, note: &mut dyn FnMut()) {
        self.switch_to(focus);
        let as_window = |source| match source {
            Source::Window(hwnd) => Some(window::hwnd(hwnd)),
            Source::Display(_) => None,
        };
        let (window, front) = (as_window(source), as_window(focus));
        if self.elevated.is_some() {
            let pointer = event_position(&event).map(|position| point(source, position));
            self.choose_route(&[source, focus], pointer);
        }
        match event {
            InputEvent::MouseDrag { button: MouseButton::Left, .. }
            | InputEvent::MouseUp { button: MouseButton::Left, .. }
                if matches!(self.drag, Drag::HandedOver) =>
            {
                if matches!(event, InputEvent::MouseUp { .. }) {
                    self.drag = Drag::None;
                    // The window drag ended: the modifiers pressed for the button (W-99) go as after any release.
                    self.release_pointer_modifiers("window drag end");
                }
            }
            InputEvent::MouseMove { position, .. } | InputEvent::MouseDrag { position, .. } => {
                let (x, y) = point(source, position);
                if self.has_moved_pointer {
                    self.send(&[input::move_to(x, y)]);
                } else {
                    // Without a button press to wait for, the first move would otherwise be lost (S14, W-33).
                    input::move_and_wait_with(self.sink(), x, y, Duration::from_millis(30));
                    self.has_moved_pointer = true;
                }
                if matches!(event, InputEvent::MouseDrag { button: MouseButton::Left, .. })
                    && let Some(target) = window
                    && window::placed_frame(target).is_none()
                {
                    self.hand_over_window_drag(target, stream_id);
                }
            }
            InputEvent::MouseDown { button, position, modifiers, .. } => {
                let (x, y) = point(source, position);
                if !input::is_on_screen(x, y) {
                    return;
                }
                // A button Windows has down that this connection does not hold would make this press no press at all.
                self.release_stray_buttons();
                // Clicking a window brings it to the front on Windows too, but keys typed next need it there now.
                if let Some(front) = front
                    && !input::is_in_front(front)
                {
                    self.bring_to_front(front);
                }
                note();
                // The click carries the modifiers of its flags (W-99): a new target let go of everything and the client
                // does not send its held modifiers again, so a Ctrl+click or Shift+click on another window was a plain
                // click. Modifiers another connection left down are let go first, as before a key (W-98). Pressed after
                // the window came to the front: its Alt-tap fallback with Shift held would switch the input language.
                let strokes = self.translator.pointer_modifiers(modifiers);
                self.send_key_down(strokes, "mouse down");
                input::move_and_wait_with(self.sink(), x, y, Duration::from_millis(30));
                self.has_moved_pointer = true;
                if button == MouseButton::Left
                    && let Some(target) = window
                {
                    self.drag = Drag::Pressed(window::frame(target));
                }
                self.buttons.insert(button as u8);
                self.send(&[input::button(button, true)]);
            }
            InputEvent::MouseUp { button, position, .. } => {
                let (x, y) = point(source, position);
                self.send(&[input::move_to(x, y)]);
                if self.buttons.remove(&(button as u8)) {
                    self.send(&[input::button(button, false)]);
                }
                // The modifiers pressed for the buttons (W-99) go once every button is up, after the release.
                self.release_pointer_modifiers("mouse up");
            }
            InputEvent::Scroll { value } => self.scroll(source, value),
            // 半角/全角 toggles the input method once per press (`VK_KANJI` flips its real state, so nothing is read here):
            // only a press that is not a repeat acts, a repeat or a release is dropped, and nothing is held.
            InputEvent::Key { key_code, is_down, is_repeat, modifiers } if is_tap_key(key_code) => {
                if is_down && !is_repeat && front.is_none_or(|front| self.ready_for_keys(front, "key dropped")) {
                    note();
                    let strokes = self.translator.tap(key_code, modifiers);
                    self.send_key_down(strokes, "tap");
                }
            }
            InputEvent::Key { key_code, is_down, modifiers, .. } => {
                if !is_down || front.is_none_or(|front| self.ready_for_keys(front, "key dropped")) {
                    let strokes = self.translator.key(key_code, is_down, modifiers);
                    if is_down {
                        note();
                        self.send_key_down(strokes, "key down");
                    } else {
                        self.send(&input::keys(&strokes));
                        self.log_modifiers("key up");
                    }
                }
            }
            InputEvent::FlagsChanged { key_code, modifiers } => {
                // Releases always go through, so that nothing stays held.
                let strokes = self.translator.flags_changed(key_code, modifiers);
                self.send(&input::keys(&strokes));
                self.log_modifiers("modifier key");
            }
            InputEvent::Text { value } => {
                // Typed Unicode with a Ctrl down is a shortcut, not the text.
                let strays = self.release_stray_modifiers(&[]);
                self.send(&input::keys(&strays));
                if let Some(front) = front {
                    if self.ready_for_keys(front, "text dropped") {
                        note();
                        type_text(self.sink(), front, &value);
                    }
                } else {
                    note();
                    type_text(self.sink(), unsafe { GetForegroundWindow() }, &value);
                }
            }
        }
    }

    fn probe_drag_out(&mut self, target: Source, drag_id: u32, position: NormalizedPoint) {
        let offer = |outbox: &Outbox, items| outbox.send(ControlMessage::DragOutOffer { drag_id, items });
        // Only while the client's left button is down here (a forwarded drag) and not on a whole display.
        if self.drag_out.is_some() || matches!(target, Source::Display(_)) || !self.buttons.contains(&(MouseButton::Left as u8)) {
            return offer(&self.outbox, None);
        }
        let point = point(target, position);
        let Some((catcher, paths)) = Catcher::begin(point) else { return offer(&self.outbox, None) };
        match Manifest::build(&paths) {
            Ok(manifest) if !manifest.items.is_empty() => {
                self.drag_out = Some(DragOut { drag_id, catcher, paths, deadline: Instant::now() + drag_catcher::HOLD_TIMEOUT });
                offer(&self.outbox, Some(manifest.items));
            }
            _ => offer(&self.outbox, None),
        }
    }

    /// Once every button is up, lets go of the modifiers pressed for the press (W-99, `KeyTranslator::pointer_modifiers`):
    /// after a release, and wherever the button stops being this connection's (a drag-out's drop or end, a window drag
    /// handed over to the client), since no release may follow.
    fn release_pointer_modifiers(&mut self, reason: &str) {
        if !self.buttons.is_empty() {
            return;
        }
        let strokes = self.translator.pointer_released();
        if !strokes.is_empty() {
            self.send(&input::keys(&strokes));
            self.log_modifiers(reason);
        }
    }

    fn request_drag_out(&mut self, drag_id: u32, deliver: Box<dyn FnOnce(Option<Vec<PathBuf>>) + Send>) {
        match self.drag_out.take() {
            Some(drag) if drag.drag_id == drag_id => {
                // The release is the drop: this thread does not hold the button any more, nor its modifiers.
                self.buttons.remove(&(MouseButton::Left as u8));
                self.release_pointer_modifiers("drag out drop");
                self.drag = Drag::None;
                let paths = drag.catcher.release(drag.paths);
                deliver(if paths.is_empty() { None } else { Some(paths) });
            }
            other => {
                self.drag_out = other;
                deliver(None);
            }
        }
    }

    fn end_drag_out(&mut self, drag_id: u32) {
        if self.drag_out.as_ref().is_some_and(|drag| drag.drag_id == drag_id) {
            self.end_drag_out_now();
        }
    }

    /// Cancels the drag at the catcher, if there is one.
    fn end_drag_out_now(&mut self) {
        if let Some(drag) = self.drag_out.take() {
            self.buttons.remove(&(MouseButton::Left as u8));
            self.release_pointer_modifiers("drag out end");
            self.drag = Drag::None;
            drag.catcher.cancel();
        }
    }

    fn check_drag_out(&mut self) {
        if self.drag_out.as_ref().is_some_and(|drag| drag.deadline <= Instant::now()) {
            log!("input: no drop within {} s; cancelling the drag", drag_catcher::HOLD_TIMEOUT.as_secs());
            self.end_drag_out_now();
        }
    }

    /// Drops `paths` on what is at `position` of the target, in front. Returns `Rejected` without starting OLE when
    /// the screen is locked, the target window is gone, or the point is off the screen.
    fn drop_files(&mut self, target: Source, focus: Source, position: NormalizedPoint, paths: &[PathBuf]) -> DropOutcome {
        if !accepts_menu_input() {
            return DropOutcome::Rejected;
        }
        if let Source::Window(hwnd) = target
            && !unsafe { IsWindow(Some(window::hwnd(hwnd))) }.as_bool()
        {
            return DropOutcome::Rejected;
        }
        self.switch_to(focus);
        let (x, y) = point(target, position);
        if !input::is_on_screen(x, y) {
            return DropOutcome::Rejected;
        }
        if let Source::Window(hwnd) = focus {
            let front = window::hwnd(hwnd);
            if !input::is_in_front(front) {
                self.bring_to_front(front);
            }
        }
        self.has_moved_pointer = true;
        if let Source::Window(hwnd) = target {
            super::stream::note_drop_target(hwnd);
        }
        let outcome = drop_source::drop_files(paths, (x, y));
        if let Source::Window(hwnd) = target {
            super::stream::finish_drop_target(hwnd);
        }
        let label = match &outcome {
            DropOutcome::Accepted => "accepted",
            DropOutcome::Rejected => "rejected",
            DropOutcome::Pending(_) => "pending",
        };
        log!("input: dropped {} item(s) at ({x}, {y}): {label}", paths.len());
        outcome
    }

    /// If the press is moving the window (same size, moved by 2 pixels or more), releases the button, puts the window
    /// back and lets the client move its own window instead.
    fn hand_over_window_drag(&mut self, target: HWND, stream_id: u32) {
        let Drag::Pressed(start) = self.drag else { return };
        let current = window::frame(target);
        if !is_window_move(rect(start), rect(current)) {
            return;
        }
        self.send(&[input::button(MouseButton::Left, false)]);
        self.buttons.remove(&(MouseButton::Left as u8));
        // The client moves its own window from here and may send no release: the modifiers of the press go now.
        self.release_pointer_modifiers("window drag handed over");
        // The release ends Windows' move loop, which may still place the window once more; put it back after that.
        let deadline = std::time::Instant::now() + Duration::from_millis(300);
        while window::is_moving_or_sizing(target) && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        for _ in 0..3 {
            window::move_visible(target, start.left, start.top);
            thread::sleep(Duration::from_millis(30));
            let now = window::frame(target);
            if now.left == start.left && now.top == start.top {
                break;
            }
        }
        self.drag = Drag::HandedOver;
        // The remote frame was put back under a stationary pointer; the rest of this drag is local.
        input::clear_nonclient_hover(target);
        log!("input: window 0x{:X} dragged by the app; handed over to the client", window::value(target));
        self.outbox.send(ControlMessage::BeginWindowDrag { stream_id });
    }

    /// Whether `target` is in front (brought there if it was not), for what the caller is about to do; `dropped` says in
    /// the log what was not done when it did not come (W-114: a focus request once logged "keys dropped" with no key sent).
    fn ready_for_keys(&self, target: HWND, dropped: &str) -> bool {
        if input::is_in_front(target) || self.bring_to_front(target) {
            return true;
        }
        log!("input: window 0x{:X} did not come to the front; {dropped}", window::value(target));
        false
    }

    fn scroll(&mut self, source: Source, scroll: Scroll) {
        let (x, y) = point(source, scroll.position);
        if !input::is_on_screen(x, y) {
            return;
        }
        self.send(&[input::move_to(x, y)]);
        let notches = |delta: i32| {
            if scroll.is_continuous { f64::from(delta) / PIXELS_PER_NOTCH } else { f64::from(delta) }
        };
        // Up is positive on both systems; horizontally the Mac's positive is left, Windows' right.
        self.wheel.0 += notches(scroll.delta_y) * 120.0;
        self.wheel.1 -= notches(scroll.delta_x) * 120.0;
        let mut inputs = Vec::new();
        let mut sent = Vec::new();
        for (amount, horizontal) in [(&mut self.wheel.0, false), (&mut self.wheel.1, true)] {
            let whole = amount.trunc();
            if whole != 0.0 {
                inputs.push(input::wheel(whole as i32, horizontal));
                sent.push((whole as i32, horizontal));
                *amount -= whole;
            }
        }
        self.send(&inputs);
        self.scroll_trace.record(&scroll, &sent);
    }
}

/// `SendInput`, logging when Windows takes fewer events than given (the desktop not accepting input, a session not
/// active, or a blocked call; UIPI blocking is not reported here).
fn send(inputs: &[INPUT]) -> u32 {
    let sent = input::send(inputs);
    if (sent as usize) < inputs.len() {
        log!("input: SendInput took {sent} of {} events: {}", inputs.len(), windows::core::Error::from_thread());
    }
    sent
}

fn rect(frame: RECT) -> Rect {
    Rect::new(
        f64::from(frame.left),
        f64::from(frame.top),
        f64::from(frame.right - frame.left),
        f64::from(frame.bottom - frame.top),
    )
}

fn button_from(value: u8) -> MouseButton {
    match value {
        0 => MouseButton::Left,
        1 => MouseButton::Right,
        _ => MouseButton::Other,
    }
}

/// The place of what a stream shows on the desktop, in physical pixels: a window's visible frame, or a display.
pub(super) fn source_frame(source: Source) -> RECT {
    match source {
        Source::Window(hwnd) => {
            let target = window::hwnd(hwnd);
            window::placed_frame(target).unwrap_or_else(|| window::frame(target))
        }
        Source::Display(monitor) => display::list()
            .into_iter()
            .find(|display| display.monitor == monitor)
            .map(|display| display.frame)
            .unwrap_or_default(),
    }
}

/// A fraction of the window's visible frame, or of the display, in physical pixels of the desktop. A client that works a
/// display without a picture goes on to the display beside it: a place outside 0…1 that another display has is taken as it
/// is (G-118).
fn point(source: Source, position: NormalizedPoint) -> (i32, i32) {
    let frame = source_frame(source);
    let width = f64::from(frame.right - frame.left - 1).max(0.0);
    let height = f64::from(frame.bottom - frame.top - 1).max(0.0);
    let at = |x: f64, y: f64| (frame.left + (x * width).round() as i32, frame.top + (y * height).round() as i32);
    if matches!(source, Source::Display(_)) {
        let (x, y) = at(position.x, position.y);
        if input::is_on_screen(x, y) {
            return (x, y);
        }
    }
    at(position.x.clamp(0.0, 1.0), position.y.clamp(0.0, 1.0))
}

/// The position of an event of the pointer.
pub(super) fn event_position(event: &InputEvent) -> Option<NormalizedPoint> {
    match event {
        InputEvent::MouseMove { position, .. }
        | InputEvent::MouseDrag { position, .. }
        | InputEvent::MouseDown { position, .. }
        | InputEvent::MouseUp { position, .. } => Some(*position),
        InputEvent::Scroll { value } => Some(value.position),
        InputEvent::Key { .. } | InputEvent::FlagsChanged { .. } | InputEvent::Text { .. } => None,
    }
}

/// Unicode text with the input method closed meanwhile, then opened again if it was. Typed in paced pieces
/// (`dm_core::typing`), since Notepad mangled text with spaces sent in one go (W-72).
fn type_text(sink: &dyn InputSink, target: HWND, text: &str) {
    let was_open = sink.input_method_open(target) == Some(true);
    if was_open {
        sink.set_input_method_open(target, false);
    }
    if !input::type_paced_with(sink, text) {
        log!("input: SendInput took fewer events than the typed text has: {}", windows::core::Error::from_thread());
    }
    if was_open {
        // After the characters are taken: they are queued messages of the target's thread.
        thread::sleep(Duration::from_millis(30));
        sink.set_input_method_open(target, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_drop_expires_before_execution_when_timeout_elapses() {
        let state = Arc::new(AtomicU8::new(JOB_QUEUED));
        let (_done, result) = mpsc::channel();
        let outcome = await_drop_job(&state, result, Duration::from_millis(10));
        assert!(matches!(outcome, DropResult::Rejected));
        assert_eq!(state.load(Ordering::Acquire), JOB_EXPIRED);
        assert!(state.compare_exchange(JOB_QUEUED, JOB_STARTED, Ordering::AcqRel, Ordering::Acquire).is_err());
    }

    #[test]
    fn started_drop_waits_for_result_instead_of_treating_timeout_as_rejected() {
        let state = Arc::new(AtomicU8::new(JOB_STARTED));
        let (done, result) = mpsc::channel();
        let sender = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            let _ = done.send(DropOutcome::Accepted);
        });
        let outcome = await_drop_job(&state, result, Duration::from_millis(5));
        sender.join().unwrap();
        assert!(matches!(outcome, DropResult::Accepted));

        let state2 = Arc::new(AtomicU8::new(JOB_STARTED));
        let (_done2, result2) = mpsc::channel();
        drop(_done2);
        assert!(matches!(await_drop_job(&state2, result2, Duration::from_millis(5)), DropResult::Uncertain));
    }
}
