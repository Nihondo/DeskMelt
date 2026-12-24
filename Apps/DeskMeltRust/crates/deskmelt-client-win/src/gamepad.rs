//! XInput is polled only for the foreground viewer. Focus loss, menus, disconnects and profile changes release inputs.
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use dm_client_core::connection::{State as ConnectionState, WindowEvent, WindowKey};
use dm_client_core::driver::Handle;
use dm_client_core::gamepad_channel::GamepadValues;
use dm_client_core::gamepad_keys::{GamepadKeyMapper, GamepadProfile};
use dm_client_core::gamepad_merge::merged;
use dm_client_core::gamepad_pump::{PadPump, filter_stick};
use dm_client_core::key_palette::KeyPaletteLibrary;
use dm_protocol::{NormalizedPoint, ServerCapability};
use windows::Win32::UI::Input::XboxController::{XInputGetState, XINPUT_STATE};

static MENU_OPEN: AtomicBool = AtomicBool::new(false);

pub fn set_menu_open(is_open: bool) { MENU_OPEN.store(is_open, Ordering::Release); }

fn library() -> &'static Mutex<KeyPaletteLibrary> {
    static LIBRARY: OnceLock<Mutex<KeyPaletteLibrary>> = OnceLock::new();
    LIBRARY.get_or_init(|| Mutex::new(KeyPaletteLibrary::load(&crate::store::roaming().join("key_palette.json"))))
}

pub fn profiles() -> Vec<GamepadProfile> { library().lock().expect("pad library").gamepad_profiles() }

pub fn profile(id: uuid::Uuid) -> Option<GamepadProfile> { library().lock().expect("pad library").gamepad_profile(id) }

/// Changes the profiles (Settings › Game Controller, W-125) and saves them. The forwarders read the app's profile again
/// at their next poll, so a change applies from the next press.
pub fn change_library<T>(body: impl FnOnce(&mut KeyPaletteLibrary) -> T) -> T {
    let mut library = library().lock().expect("pad library");
    let result = body(&mut library);
    if let Err(error) = library.save(&crate::store::roaming().join("key_palette.json")) { dm_win::log!("cannot save controller profiles: {error}"); }
    result
}

/// The XInput slots (0–3) a controller is connected to now; XInput gives no names.
pub fn connected_slots() -> Vec<u32> {
    (0..4).filter(|&index| {
        let mut state = XINPUT_STATE::default();
        unsafe { XInputGetState(index, &mut state) == 0 }
    }).collect()
}

fn poll() -> Option<GamepadValues> {
    let pads: Vec<_> = (0..4).filter_map(|index| {
        let mut state = XINPUT_STATE::default();
        if unsafe { XInputGetState(index, &mut state) } != 0 { return None; }
        let p = state.Gamepad;
        let (left_stick_x, left_stick_y) = filter_stick(p.sThumbLX, p.sThumbLY, 7849.0);
        let (right_stick_x, right_stick_y) = filter_stick(p.sThumbRX, p.sThumbRY, 8689.0);
        // XInput's bits are not the wire's (A is 0x1000 there, 1 << 0 here).
        Some(GamepadValues { buttons: dm_core::gamepad::wire_buttons_from_xinput(p.wButtons.0),
            left_trigger: if p.bLeftTrigger <= 30 { 0 } else { u16::from(p.bLeftTrigger) * 257 },
            right_trigger: if p.bRightTrigger <= 30 { 0 } else { u16::from(p.bRightTrigger) * 257 },
            left_stick_x, left_stick_y, right_stick_x, right_stick_y })
    }).collect();
    (!pads.is_empty()).then(|| merged(pads))
}

struct State {
    active: bool,
    stream: u32,
    pointer: NormalizedPoint,
    mapper: GamepadKeyMapper,
    last: Option<GamepadValues>,
}

pub struct Forwarder {
    state: Arc<Mutex<State>>,
    /// Wakes the poller when the viewer becomes active (or the forwarder is dropped): an inactive viewer's thread sleeps
    /// on it instead of waking 60 times a second for nothing.
    wake: Arc<Condvar>,
    stop: Arc<AtomicBool>,
    supported: Arc<AtomicBool>,
    pump: Arc<PadPump>,
    handle: Handle,
    key: WindowKey,
    app: String,
    name: String,
    thread: Option<JoinHandle<()>>,
}

impl Forwarder {
    pub fn new(handle: Handle, key: WindowKey, stream: u32, app: String, name: String) -> Self {
        let state = Arc::new(Mutex::new(State { active: false, stream, pointer: NormalizedPoint { x: 0.5, y: 0.5 }, mapper: GamepadKeyMapper::new(), last: None }));
        let wake = Arc::new(Condvar::new());
        let stop = Arc::new(AtomicBool::new(false));
        let supported = Arc::new(AtomicBool::new(false));
        let wire = handle.clone();
        let pump = Arc::new(PadPump::new(move |packet| wire.send_gamepad(packet)));
        let (worker_state, worker_wake, worker_stop, worker_supported, worker_pump, worker_handle, worker_app) =
            (state.clone(), wake.clone(), stop.clone(), supported.clone(), pump.clone(), handle.clone(), app.clone());
        let thread = thread::Builder::new().name("deskmelt-xinput".into()).spawn(move || {
            // `Instant - Duration` panics within a second of the clock's start.
            let mut checked_at = Instant::now().checked_sub(Duration::from_secs(1)).unwrap_or_else(Instant::now);
            loop {
                {
                    // `activate` and `Drop` change their flag under this lock before they notify, so no wake-up is lost.
                    let mut state = worker_state.lock().expect("pad state");
                    while !state.active && !worker_stop.load(Ordering::Acquire) {
                        state = worker_wake.wait(state).expect("pad state");
                    }
                }
                if worker_stop.load(Ordering::Acquire) { break; }
                thread::sleep(Duration::from_millis(16));
                let (active, stream) = { let state = worker_state.lock().expect("pad state"); (state.active, state.stream) };
                if !active { continue; }
                if MENU_OPEN.load(Ordering::Acquire) {
                    let mut state = worker_state.lock().expect("pad state");
                    let pointer = state.pointer;
                    let events = state.mapper.release_all(pointer, 0);
                    worker_pump.detach(state.stream);
                    state.last = None;
                    if !events.is_empty() { worker_handle.call(move |c| { for event in events { c.window_event(key, WindowEvent::Input(event)); } }); }
                    continue;
                }
                let polled = poll();
                let unchanged = worker_state.lock().expect("pad state").last == polled;
                if unchanged && checked_at.elapsed() < Duration::from_secs(1) { continue; }
                checked_at = Instant::now();
                let Some((connected, has_pad, offset)) = worker_handle.query(|c| (c.state() == &ConnectionState::Connected, c.supports(ServerCapability::VirtualGamepad), c.clock_offset())) else { continue };
                worker_supported.store(has_pad, Ordering::Relaxed);
                let values = if connected { polled } else { None };
                let (direct, profile) = { let library = library().lock().expect("pad library"); (has_pad && library.sends_controller_directly(&worker_app), library.gamepad_profile_for_app(&worker_app)) };
                let mut state = worker_state.lock().expect("pad state");
                if !state.active || state.stream != stream { continue; }
                if values == state.last { continue; }
                state.last = values;
                worker_pump.set_clock_offset(offset);
                let pointer = state.pointer;
                let events = match values {
                    Some(values) if direct => { worker_pump.send(values, stream); Vec::new() }
                    Some(values) => state.mapper.update(&values, &profile, pointer, 0),
                    None => { worker_pump.detach(stream); state.mapper.release_all(pointer, 0) }
                };
                worker_handle.call(move |c| { for event in events { c.window_event(key, WindowEvent::Input(event)); } });
            }
        }).expect("XInput worker starts");
        Self { state, wake, stop, supported, pump, handle, key, app, name, thread: Some(thread) }
    }

    pub fn activate(&self, active: bool) {
        let mut state = self.state.lock().expect("pad state");
        state.active = active;
        if !active {
            let pointer = state.pointer;
            let events = state.mapper.release_all(pointer, 0);
            self.pump.detach(state.stream);
            let key = self.key;
            self.handle.call(move |c| { for event in events { c.window_event(key, WindowEvent::Input(event)); } });
        }
        state.last = None;
        drop(state);
        self.wake.notify_all();
    }

    pub fn rebind(&self, stream: u32) {
        self.activate(false);
        self.state.lock().expect("pad state").stream = stream;
        self.pump.reset();
    }

    pub fn pointer(&self, pointer: NormalizedPoint) { self.state.lock().expect("pad state").pointer = pointer; }

    pub fn menu_state(&self) -> (bool, bool, uuid::Uuid) {
        let library = library().lock().expect("pad library");
        (self.supported.load(Ordering::Relaxed), library.sends_controller_directly(&self.app), library.gamepad_profile_for_app(&self.app).id)
    }

    pub fn choose(&self, profile: Option<uuid::Uuid>) {
        self.activate(false);
        let mut library = library().lock().expect("pad library");
        if let Some(id) = profile { library.assign_gamepad_profile(id, &self.app, &self.name); }
        else { let direct = !library.sends_controller_directly(&self.app); library.set_sends_controller_directly(direct, &self.app, &self.name); }
        if let Err(error) = library.save(&crate::store::roaming().join("key_palette.json")) { dm_win::log!("cannot save controller profile: {error}"); }
    }
}

impl Drop for Forwarder {
    fn drop(&mut self) {
        self.activate(false);
        {
            // Under the lock the poller reads `active` with: it either sees `stop` or is already waiting for the wake-up.
            let _state = self.state.lock().expect("pad state");
            self.stop.store(true, Ordering::Release);
        }
        self.wake.notify_all();
        if let Some(worker) = self.thread.take() { let _ = worker.join(); }
        self.pump.stop();
    }
}
