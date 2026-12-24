//! Sending on a connection from any thread: the session's reader, its worker, the streams' capture and encoder threads.

use std::io::{ErrorKind, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex};

use dm_protocol::{ControlMessage, WireMessage};

use crate::log;

/// Sends frames on the connection; any thread may use it.
#[derive(Clone)]
pub struct Outbox {
    pub(super) stream: Arc<Mutex<TcpStream>>,
}

impl Outbox {
    pub fn send(&self, message: ControlMessage) {
        self.send_wire(&WireMessage::Control(message));
    }

    pub fn send_wire(&self, message: &WireMessage) {
        match dm_protocol::encode(message) {
            Ok(frame) => {
                let mut stream = self.stream.lock().unwrap();
                if let Err(error) = stream.write_all(&frame) {
                    // Part of a frame may have gone (a write that timed out): nothing more can be sent on it. Shutting it
                    // down makes the reader thread's read fail, which ends the session.
                    // Only the timeout is logged: once shut down, every later send fails the same way.
                    if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) {
                        log!("a send waited too long, closing the connection: {error}");
                    }
                    let _ = stream.shutdown(Shutdown::Both);
                }
            }
            Err(error) => log!("cannot encode a message: {error}"),
        }
    }

    pub fn close(&self) {
        let _ = self.stream.lock().unwrap().shutdown(Shutdown::Both);
    }
}
