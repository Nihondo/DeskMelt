//! One client's game controller as a virtual pad on this PC (G-45, protocol 19). The session hands the packets to
//! a thread of their own, so that plugging the pad in (which waits for the driver) never holds up the reader, and
//! the rest is `dm_core::gamepad`: what the pad holds, when it is plugged in and removed.
//!
//! The window is not brought to the front for a pad packet: the client sends `focusWindow` when its window gets the
//! input, as for the keyboard, and XInput has no notion of a target window anyway.

use std::sync::mpsc::{self, Sender};
use std::thread;

use dm_core::gamepad::{self, Message};
use dm_protocol::GamepadPacket;

use crate::log;
use crate::win::{clock, vigem};

/// The session's side of its gamepad thread. Dropping it ends the thread, which unplugs the pad.
pub struct Gamepad {
    messages: Sender<Message>,
}

impl Gamepad {
    /// Nothing is plugged in before the first packet.
    pub fn start() -> Option<Self> {
        let (messages, receiver) = mpsc::channel();
        thread::Builder::new()
            .name("gamepad".into())
            .spawn(move || gamepad::serve(receiver, vigem::Vigem, |line| log!("gamepad: {line}")))
            .map_err(|error| log!("gamepad: no thread: {error}"))
            .ok()?;
        Some(Self { messages })
    }

    /// A packet for a stream that is open.
    pub fn packet(&self, packet: GamepadPacket) {
        let _ = self.messages.send(Message::Packet { packet, arrival_ns: clock::now_ns() });
    }

    pub fn stream_closed(&self, stream_id: u32) {
        let _ = self.messages.send(Message::StreamClosed(stream_id));
    }

    /// For the thread that watches the session state (`Message::Blocked`). The thread ends with this `Gamepad`
    /// whether or not such a sender is left.
    pub fn sender(&self) -> Sender<Message> {
        self.messages.clone()
    }
}

impl Drop for Gamepad {
    fn drop(&mut self) {
        let _ = self.messages.send(Message::End);
    }
}
