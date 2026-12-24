//! What happens to the windows being shown (`WindowTracker` on the Mac): one thread for the whole server holds
//! `SetWinEventHook` hooks (they need a message loop) and passes each event to the streams of that window.
//!
//! Windows reports moves and size changes as location changes of the window object, and dialogs, menus and the IME's
//! candidate window as other top-level windows being shown, or uncloaked (S12).

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Instant;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE,
    EVENT_OBJECT_SHOW, EVENT_OBJECT_STATECHANGE, EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, GetMessageW, MSG,
    TranslateMessage, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

use super::window;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Moved, resized or retitled.
    Changed,
    Minimized(bool),
    Destroyed,
    /// A top-level window owned (directly or further up) by the tracked one was shown.
    OwnedShown(usize),
    /// Some top-level window of another process was shown or uncloaked (`true`), hidden or cloaked: streams that
    /// follow the IME's candidate window look at these.
    OtherWindow(usize, bool),
}

struct Subscriber {
    hwnd: usize,
    sender: Sender<Event>,
    /// Wants `OtherWindow` too.
    others: bool,
}

static SUBSCRIBERS: Mutex<Vec<Subscriber>> = Mutex::new(Vec::new());
/// Those told of every top-level window that comes to the front, and when (W-126).
static FOREGROUND: Mutex<Vec<Sender<(usize, Instant)>>> = Mutex::new(Vec::new());
static STARTED: OnceLock<()> = OnceLock::new();

/// Events about `hwnd` until the receiver is dropped. With `others`, also every other top-level window shown or hidden.
pub fn subscribe(hwnd: HWND, others: bool) -> Receiver<Event> {
    STARTED.get_or_init(start);
    let (sender, receiver) = mpsc::channel();
    SUBSCRIBERS.lock().unwrap().push(Subscriber { hwnd: window::value(hwnd), sender, others });
    receiver
}

/// Every top-level window that comes to the front, with the time it did, until the receiver is dropped.
pub fn subscribe_foreground() -> Receiver<(usize, Instant)> {
    STARTED.get_or_init(start);
    let (sender, receiver) = mpsc::channel();
    FOREGROUND.lock().unwrap().push(sender);
    receiver
}

fn start() {
    let _ = thread::Builder::new().name("window events".into()).spawn(|| {
        let ranges = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_SHOW),
            (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
            (EVENT_OBJECT_STATECHANGE, EVENT_OBJECT_STATECHANGE),
        ];
        let _hooks: Vec<HWINEVENTHOOK> = ranges
            .into_iter()
            .map(|(first, last)| unsafe {
                SetWinEventHook(
                    first,
                    last,
                    None,
                    Some(callback),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            })
            .collect();
        let mut message = MSG::default();
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    });
}

/// Sends `event` to the subscribers `pick` chooses, dropping those whose receiver is gone.
fn deliver(pick: impl Fn(&Subscriber) -> Option<Event>) {
    SUBSCRIBERS.lock().unwrap().retain(|subscriber| match pick(subscriber) {
        Some(event) => subscriber.sender.send(event).is_ok(),
        None => true,
    });
}

unsafe extern "system" fn callback(_: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    // Refresh verified caption-button bounds when their availability or position changes.
    // OBJID_TITLEBAR = -2; titlebar child 5 is Close. Ignore other accessibility parts.
    if matches!(event, EVENT_OBJECT_STATECHANGE | EVENT_OBJECT_LOCATIONCHANGE)
        && ((object == -2 && matches!(child, 0 | 5)) || (object == 0 && child == 0))
        && !hwnd.is_invalid() && window::is_top_level(hwnd)
    {
        let value = window::value(hwnd);
        deliver(|subscriber| (subscriber.hwnd == value).then_some(Event::Changed));
        return;
    }
    // Whole windows only, not their parts (carets, scroll bars) or children.
    if object != 0 || child != 0 || hwnd.is_invalid() || !window::is_top_level(hwnd) {
        return;
    }
    let value = window::value(hwnd);
    if event == EVENT_SYSTEM_FOREGROUND {
        let at = Instant::now();
        FOREGROUND.lock().unwrap().retain(|sender| sender.send((value, at)).is_ok());
        return;
    }
    let own = match event {
        EVENT_OBJECT_LOCATIONCHANGE | EVENT_OBJECT_NAMECHANGE => Some(Event::Changed),
        EVENT_SYSTEM_MINIMIZESTART => Some(Event::Minimized(true)),
        EVENT_SYSTEM_MINIMIZEEND => Some(Event::Minimized(false)),
        EVENT_OBJECT_DESTROY => Some(Event::Destroyed),
        _ => None,
    };
    if let Some(own) = own {
        deliver(|subscriber| (subscriber.hwnd == value).then_some(own));
        return;
    }
    let shown = matches!(event, EVENT_OBJECT_SHOW | EVENT_OBJECT_UNCLOAKED);
    if event == EVENT_OBJECT_SHOW {
        let owners = owner_chain(hwnd);
        deliver(|subscriber| owners.contains(&subscriber.hwnd).then_some(Event::OwnedShown(value)));
    }
    deliver(|subscriber| (subscriber.others && subscriber.hwnd != value).then_some(Event::OtherWindow(value, shown)));
}

/// The windows owning `hwnd`, nearest first.
fn owner_chain(hwnd: HWND) -> Vec<usize> {
    let mut owners = Vec::new();
    let mut current = window::WindowSummary::of(hwnd).owner;
    while current != 0 && owners.len() < 16 {
        owners.push(current);
        current = window::WindowSummary::of(window::hwnd(current)).owner;
    }
    owners
}
