//! Rate-limited gamepad channel and timer shared by desktop and mobile clients.
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use crate::clock;
use crate::gamepad_channel::{GamepadChannel, GamepadValues, Outcome};
use dm_protocol::GamepadPacket;

/// XInput reports unfiltered axes. Remove a radial dead zone without introducing a jump at its edge.
pub fn filter_stick(x: i16, y: i16, dead_zone: f64) -> (i16, i16) {
    let length = f64::from(x).hypot(f64::from(y));
    if length <= dead_zone { return (0, 0); }
    let factor = ((length - dead_zone) / (32767.0 - dead_zone)).clamp(0.0, 1.0) * 32767.0 / length;
    ((f64::from(x) * factor).round() as i16, (f64::from(y) * factor).round() as i16)
}

struct PumpState {
    channel: GamepadChannel,
    /// When the channel asked to be flushed.
    wake_at: Option<Instant>,
    is_stopped: bool,
}

struct Shared {
    state: Mutex<PumpState>,
    signal: Condvar,
    send: Box<dyn Fn(GamepadPacket) + Send + Sync>,
}

/// The channel with its timer: `send` and `detach` may be called from any thread.
pub struct PadPump {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl PadPump {
    /// `send` puts a packet on the wire (it must not block).
    pub fn new(send: impl Fn(GamepadPacket) + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(PumpState { channel: GamepadChannel::new(), wake_at: None, is_stopped: false }),
            signal: Condvar::new(),
            send: Box::new(send),
        });
        let worker = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("deskmelt-gamepad".into())
            .spawn(move || Self::run(&worker))
            .expect("the gamepad thread starts");
        Self { shared, thread: Mutex::new(Some(thread)) }
    }

    fn run(shared: &Shared) {
        let mut state = shared.state.lock().expect("pad state");
        loop {
            if state.is_stopped {
                return;
            }
            match state.wake_at {
                None => state = shared.signal.wait(state).expect("pad state"),
                Some(at) => {
                    let now = Instant::now();
                    if now < at {
                        state = shared.signal.wait_timeout(state, at - now).expect("pad state").0;
                        continue;
                    }
                    state.wake_at = None;
                    let outcome = state.channel.flush(clock::now());
                    Self::act(shared, &mut state, outcome);
                }
            }
        }
    }

    fn act(shared: &Shared, state: &mut PumpState, outcome: Outcome) {
        match outcome {
            Outcome::Nothing => {}
            Outcome::Send(packet) => (shared.send)(packet),
            Outcome::WakeAfter(nanoseconds) => {
                if state.wake_at.is_none() {
                    state.wake_at = Some(Instant::now() + Duration::from_nanos(nanoseconds));
                    shared.signal.notify_one();
                }
            }
        }
    }

    /// The pad holds `values` now, for the window of `stream_id`.
    pub fn send(&self, values: GamepadValues, stream_id: u32) {
        let mut state = self.shared.state.lock().expect("pad state");
        let outcome = state.channel.send(values, stream_id, clock::now());
        Self::act(&self.shared, &mut state, outcome);
    }

    /// The pad no longer goes to the window of `stream_id`.
    pub fn detach(&self, stream_id: u32) {
        let mut state = self.shared.state.lock().expect("pad state");
        state.wake_at = None;
        if let Some(packet) = state.channel.detach(stream_id, clock::now()) {
            (self.shared.send)(packet);
        }
    }

    /// A new connection: the server knows of no pad.
    pub fn reset(&self) {
        let mut state = self.shared.state.lock().expect("pad state");
        state.channel.reset();
        state.wake_at = None;
    }

    pub fn set_clock_offset(&self, offset: Option<i64>) {
        self.shared.state.lock().expect("pad state").channel.set_clock_offset(offset);
    }

    /// Ends the timer thread. Safe to call twice.
    pub fn stop(&self) {
        self.shared.state.lock().expect("pad state").is_stopped = true;
        self.shared.signal.notify_all();
        if let Some(thread) = self.thread.lock().ok().and_then(|mut thread| thread.take()) {
            let _ = thread.join();
        }
    }
}

impl Drop for PadPump {
    fn drop(&mut self) {
        self.stop();
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_stick_inside_the_dead_zone_is_centred_and_a_diagonal_stays_in_the_circle() {
        assert_eq!(filter_stick(3000, 4000, 7849.0), (0, 0));
        let diagonal = filter_stick(i16::MAX, i16::MAX, 7849.0);
        assert!(f64::from(diagonal.0).hypot(f64::from(diagonal.1)) <= 32768.0);
    }
    #[test]
    fn the_pump_sends_a_button_at_once_and_holds_back_stick_noise_until_the_interval_is_over() {
        let (sender, receiver) = mpsc::channel();
        let pump = PadPump::new(move |packet| {
            let _ = sender.send(packet);
        });
        let stick = |x: i16| GamepadValues { left_stick_x: x, ..Default::default() };
        pump.send(stick(0), 1);
        pump.send(stick(100), 1);
        pump.send(stick(200), 1);
        let first = receiver.recv_timeout(Duration::from_secs(1)).expect("the first state");
        assert_eq!(first.left_stick_x, 0);
        let held = receiver.recv_timeout(Duration::from_secs(1)).expect("the held back state");
        assert_eq!(held.left_stick_x, 200, "the latest value goes after the interval");
        assert!(receiver.recv_timeout(Duration::from_millis(50)).is_err(), "nothing else");
        pump.detach(1);
        let detach = receiver.recv_timeout(Duration::from_secs(1)).expect("detach");
        assert_eq!(detach.kind, GamepadPacket::KIND_DETACH);
        pump.stop();
        pump.stop();
    }
}
