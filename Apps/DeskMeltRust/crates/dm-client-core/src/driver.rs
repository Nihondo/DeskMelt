//! Runs a `HostConnection` on a thread of its own: opens the TCP connection, reads frames, writes messages, keeps the
//! timers, and gives what the platform has to act on to a callback (`DriverEvent`). Everything the platform wants of
//! the connection goes through the `Handle` as a closure that runs on the driver's thread, so the state machine is
//! never touched from two threads.
//!
//! Plain `std::net` with a reader thread and a writer thread per connection (as the Windows server's sessions are
//! built), so that it runs on the Mac as well, for the probe and the tests.
//!
//! A control message this client does not know is skipped, as the Windows server does (a version that differs is
//! refused by the server at `hello` anyway); the callback hears of it as `DriverEvent::Log`.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dm_protocol::{
    AudioPacket, ControlMessage, FrameError, HEADER_SIZE, VideoPacket, WireMessage, decode, encode, parse_header,
};

use crate::connection::{HostConnection, Output, State, Timer};

/// What the driver cannot carry out itself.
#[derive(Debug)]
// Events are handed over one at a time; boxing the window commands would only add allocations to every frame's path.
#[allow(clippy::large_enum_variant)]
pub enum DriverEvent {
    /// A window to open or do something to, the server to record, the clock offset: see `Output`.
    Output(Output),
    Video(VideoPacket),
    Audio(AudioPacket),
    /// The connection's state changed.
    State(State),
    /// Something the platform shows may have changed (the windows, the apps, the thumbnails, the last error, the session
    /// state): ask the connection (`Handle::query`). Sent after each control message; the platform coalesces them.
    Changed,
    /// Something worth a log line (a message that is not understood, a failed write).
    Log(String),
}

#[derive(Clone, Copy, Debug)]
pub struct DriverConfig {
    /// Acknowledge each video packet as it arrives (the probe has no decoder). The client acknowledges from its decoder
    /// instead (`Handle::send_control`): the server limits unacknowledged frames and measures queueing from the acks.
    pub acknowledges_video: bool,
    pub connect_timeout: Duration,
}

impl Default for DriverConfig {
    fn default() -> Self {
        Self { acknowledges_video: false, connect_timeout: Duration::from_secs(10) }
    }
}

type Call = Box<dyn FnOnce(&mut HostConnection) + Send>;

#[allow(clippy::large_enum_variant)]
enum Message {
    Call(Call),
    /// A control message to send as it is (frame acknowledgements, key frame requests), while a connection is up.
    SendControl(ControlMessage),
    /// A pad's state as a frame of its own (protocol 19), while a connection is up.
    SendGamepad(dm_protocol::GamepadPacket),
    Net { connection: u64, event: NetEvent },
    Stop,
}

enum NetEvent {
    Opened(TcpStream),
    Frame(Box<WireMessage>),
    Closed(Option<String>),
}

/// Talks to the driver from any thread.
#[derive(Clone)]
pub struct Handle {
    sender: Sender<Message>,
}

impl Handle {
    /// Runs `action` on the driver's thread against the connection; its outputs are carried out afterwards.
    pub fn call(&self, action: impl FnOnce(&mut HostConnection) + Send + 'static) {
        let _ = self.sender.send(Message::Call(Box::new(action)));
    }

    /// Runs `action` on the driver's thread and waits for what it returns (None when the driver has stopped).
    pub fn query<R: Send + 'static>(&self, action: impl FnOnce(&mut HostConnection) -> R + Send + 'static) -> Option<R> {
        let (reply, answer) = mpsc::channel();
        self.call(move |connection| {
            let _ = reply.send(action(connection));
        });
        answer.recv().ok()
    }

    /// Sends a control message that the state machine has no part in (dropped while there is no connection).
    pub fn send_control(&self, message: ControlMessage) {
        let _ = self.sender.send(Message::SendControl(message));
    }

    /// Sends a game controller's state to a server that has a virtual controller (dropped while there is no connection).
    pub fn send_gamepad(&self, packet: dm_protocol::GamepadPacket) {
        let _ = self.sender.send(Message::SendGamepad(packet));
    }
}

pub struct Driver {
    handle: Handle,
    thread: Option<JoinHandle<()>>,
}

impl Driver {
    /// Starts the thread and the connection. `on_event` runs on the driver's thread: hand the event on, do not block.
    pub fn start(
        mut connection: HostConnection,
        config: DriverConfig,
        on_event: impl FnMut(DriverEvent) + Send + 'static,
    ) -> io::Result<Self> {
        let (sender, receiver) = mpsc::channel();
        let handle = Handle { sender: sender.clone() };
        let thread = thread::Builder::new().name("deskmelt-connection".into()).spawn(move || {
            connection.start();
            Worker::new(connection, config, sender, Box::new(on_event)).run(receiver);
        })?;
        Ok(Self { handle, thread: Some(thread) })
    }

    pub fn handle(&self) -> Handle {
        self.handle.clone()
    }

    /// Closes the connection and ends the thread.
    pub fn stop(mut self) {
        self.finish();
    }

    fn finish(&mut self) {
        let _ = self.handle.sender.send(Message::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.finish();
    }
}

struct Active {
    id: u64,
    socket: Option<TcpStream>,
    writer: Option<Sender<Vec<u8>>>,
    /// Set before the driver closes the socket itself, so that the reader reports an orderly close.
    closing: Arc<AtomicBool>,
}

struct Worker {
    connection: HostConnection,
    config: DriverConfig,
    sender: Sender<Message>,
    on_event: Box<dyn FnMut(DriverEvent) + Send>,
    timers: HashMap<Timer, Instant>,
    next_connection: u64,
    active: Option<Active>,
    reported_state: Option<State>,
}

impl Worker {
    fn new(
        connection: HostConnection,
        config: DriverConfig,
        sender: Sender<Message>,
        on_event: Box<dyn FnMut(DriverEvent) + Send>,
    ) -> Self {
        Self { connection, config, sender, on_event, timers: HashMap::new(), next_connection: 0, active: None, reported_state: None }
    }

    fn run(&mut self, receiver: Receiver<Message>) {
        self.carry_out();
        loop {
            let wait = self
                .timers
                .values()
                .min()
                .map_or(Duration::from_secs(3600), |due| due.saturating_duration_since(Instant::now()));
            match receiver.recv_timeout(wait) {
                Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(message) => self.handle(message),
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = Instant::now();
            let due: Vec<Timer> = self.timers.iter().filter(|(_, at)| **at <= now).map(|(&timer, _)| timer).collect();
            for timer in due {
                self.timers.remove(&timer);
                self.connection.timer_fired(timer);
            }
            self.carry_out();
        }
        self.close_socket();
    }

    fn handle(&mut self, message: Message) {
        match message {
            Message::Call(action) => action(&mut self.connection),
            Message::SendControl(message) => self.write(&message),
            Message::SendGamepad(packet) => self.write_frame(&WireMessage::Gamepad(packet)),
            Message::Net { connection, event } => {
                if self.active.as_ref().map(|active| active.id) != Some(connection) {
                    // A connection that was replaced or cancelled.
                    if let NetEvent::Opened(stream) = event {
                        let _ = stream.shutdown(Shutdown::Both);
                    }
                    return;
                }
                self.net_event(event);
            }
            Message::Stop => {}
        }
    }

    fn net_event(&mut self, event: NetEvent) {
        match event {
            NetEvent::Opened(stream) => {
                let _ = stream.set_nodelay(true);
                // The same values as the Mac client's (P-tcp-keepalive, W-109): without an interval socket2 passes 0 ms to Windows.
                use dm_core::tcp_keepalive::{IDLE, INTERVAL, PROBES};
                let keepalive = socket2::TcpKeepalive::new().with_time(IDLE).with_interval(INTERVAL).with_retries(PROBES);
                let _ = socket2::SockRef::from(&stream).set_tcp_keepalive(&keepalive);
                let Some(active) = self.active.as_mut() else { return };
                let (frames, queue) = mpsc::channel::<Vec<u8>>();
                match (stream.try_clone(), stream.try_clone()) {
                    (Ok(for_writer), Ok(for_reader)) => {
                        spawn_writer(for_writer, queue);
                        spawn_reader(for_reader, active.id, active.closing.clone(), self.sender.clone());
                        active.socket = Some(stream);
                        active.writer = Some(frames);
                        self.connection.transport_ready();
                    }
                    _ => {
                        self.active = None;
                        self.connection.closed(Some("Could not use the connection.".into()));
                    }
                }
            }
            NetEvent::Frame(frame) => match *frame {
                WireMessage::Control(message) => {
                    self.connection.message(message);
                    (self.on_event)(DriverEvent::Changed);
                }
                WireMessage::Video(packet) => {
                    if self.config.acknowledges_video {
                        self.write(&ControlMessage::FrameAck { stream_id: packet.stream_id, frame_sequence: packet.frame_sequence });
                    }
                    (self.on_event)(DriverEvent::Video(packet));
                }
                WireMessage::Audio(packet) => (self.on_event)(DriverEvent::Audio(packet)),
                WireMessage::File(packet) => self.connection.file_packet(packet),
                // Only vibration would come this way, and no server sends it yet.
                WireMessage::Gamepad(_) => {}
            },
            NetEvent::Closed(reason) => {
                self.active = None;
                self.connection.closed(reason);
            }
        }
    }

    /// Does what the state machine asked, until it asks for nothing more (closing a connection that is still opening
    /// tells it at once, which can ask for more).
    fn carry_out(&mut self) {
        loop {
            let outputs = self.connection.take_outputs();
            if self.reported_state.as_ref() != Some(self.connection.state()) {
                self.reported_state = Some(self.connection.state().clone());
                (self.on_event)(DriverEvent::State(self.connection.state().clone()));
            }
            if outputs.is_empty() {
                return;
            }
            for output in outputs {
                match output {
                    Output::Connect => self.connect(),
                    Output::Disconnect => self.disconnect(),
                    Output::Send(message) => self.write(&message),
                    Output::SendFile(packet) => self.write_frame(&WireMessage::File(packet)),
                    Output::SetTimer { timer, after } => {
                        self.timers.insert(timer, Instant::now() + after);
                    }
                    Output::CancelTimer(timer) => {
                        self.timers.remove(&timer);
                    }
                    other => (self.on_event)(DriverEvent::Output(other)),
                }
            }
        }
    }

    fn connect(&mut self) {
        self.close_socket();
        self.next_connection += 1;
        let id = self.next_connection;
        self.active = Some(Active { id, socket: None, writer: None, closing: Arc::new(AtomicBool::new(false)) });
        let (host, port) = (self.connection.host().to_string(), self.connection.port());
        let (sender, timeout) = (self.sender.clone(), self.config.connect_timeout);
        thread::Builder::new()
            .name("deskmelt-connect".into())
            .spawn(move || {
                let event = match open(&host, port, timeout) {
                    Ok(stream) => NetEvent::Opened(stream),
                    Err(error) => NetEvent::Closed(Some(error.to_string())),
                };
                let _ = sender.send(Message::Net { connection: id, event });
            })
            .expect("a thread to connect");
    }

    fn disconnect(&mut self) {
        match self.active.as_ref().map(|active| active.socket.is_some()) {
            // Open: closing the socket makes the reader report the end.
            Some(true) => self.close_socket(),
            // Still opening: nothing to close; the attempt is forgotten and the machine told.
            Some(false) => {
                self.active = None;
                self.connection.closed(None);
            }
            None => self.connection.closed(None),
        }
    }

    fn close_socket(&mut self) {
        if let Some(active) = &self.active {
            active.closing.store(true, Ordering::Relaxed);
            if let Some(socket) = &active.socket {
                let _ = socket.shutdown(Shutdown::Both);
            }
        }
    }

    fn write(&mut self, message: &ControlMessage) {
        self.write_frame(&WireMessage::Control(message.clone()));
    }

    fn write_frame(&mut self, message: &WireMessage) {
        let Some(writer) = self.active.as_ref().and_then(|active| active.writer.as_ref()) else { return };
        match encode(message) {
            Ok(frame) => {
                let _ = writer.send(frame);
            }
            Err(error) => (self.on_event)(DriverEvent::Log(format!("cannot encode a message: {error}"))),
        }
    }
}

fn open(host: &str, port: u16, timeout: Duration) -> io::Result<TcpStream> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, format!("{host} has no address"));
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = error,
        }
    }
    Err(last)
}

fn spawn_writer(mut stream: TcpStream, frames: Receiver<Vec<u8>>) {
    thread::Builder::new()
        .name("deskmelt-writer".into())
        .spawn(move || {
            for frame in frames {
                if stream.write_all(&frame).is_err() {
                    // The reader sees the end of the connection and reports it.
                    let _ = stream.shutdown(Shutdown::Both);
                    return;
                }
            }
        })
        .expect("a thread to write");
}

/// How often a blocked read looks at whether the connection is being closed. `shutdown` wakes a blocked read on the Mac
/// but not on Windows (found on the Windows PC: a disconnect never completed), so the reader looks for itself.
const READ_POLL: Duration = Duration::from_millis(250);

fn spawn_reader(mut stream: TcpStream, connection: u64, closing: Arc<AtomicBool>, sender: Sender<Message>) {
    thread::Builder::new()
        .name("deskmelt-reader".into())
        .spawn(move || {
            let _ = stream.set_read_timeout(Some(READ_POLL));
            let reason = loop {
                match read_frame(&mut stream, &closing) {
                    Ok(Some(frame)) => {
                        let message = Message::Net { connection, event: NetEvent::Frame(Box::new(frame)) };
                        if sender.send(message).is_err() {
                            return;
                        }
                    }
                    // A message that is not understood is skipped; the stream stays in step because the length was read.
                    Ok(None) => {}
                    Err(ReadError::End) => break None,
                    Err(ReadError::Io(error)) => break (!closing.load(Ordering::Relaxed)).then(|| error.to_string()),
                    Err(ReadError::Frame(error)) => break Some(error.to_string()),
                }
            };
            let _ = sender.send(Message::Net { connection, event: NetEvent::Closed(reason) });
        })
        .expect("a thread to read");
}

enum ReadError {
    /// The peer closed the connection.
    End,
    Io(io::Error),
    Frame(FrameError),
}

/// One frame; `Ok(None)` for a control message that does not decode (unknown to this version).
fn read_frame(stream: &mut TcpStream, closing: &AtomicBool) -> Result<Option<WireMessage>, ReadError> {
    let mut header = [0u8; HEADER_SIZE];
    read_exact(stream, &mut header, true, closing)?;
    let (kind, length) = parse_header(&header).map_err(ReadError::Frame)?;
    let mut payload = vec![0u8; length];
    read_exact(stream, &mut payload, false, closing)?;
    match decode(kind, &payload) {
        Ok(message) => Ok(Some(message)),
        Err(FrameError::Json(_)) => Ok(None),
        Err(error) => Err(ReadError::Frame(error)),
    }
}

fn read_exact(stream: &mut TcpStream, buffer: &mut [u8], at_frame_start: bool, closing: &AtomicBool) -> Result<(), ReadError> {
    let mut filled = 0;
    while filled < buffer.len() {
        match stream.read(&mut buffer[filled..]) {
            Ok(0) if filled == 0 && at_frame_start => return Err(ReadError::End),
            Ok(0) => return Err(ReadError::Io(io::ErrorKind::UnexpectedEof.into())),
            Ok(count) => filled += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            // The poll interval ran out: what was read so far is kept, unless the connection is being closed.
            Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                if closing.load(Ordering::Relaxed) {
                    return Err(ReadError::End);
                }
            }
            Err(error) => return Err(ReadError::Io(error)),
        }
    }
    Ok(())
}
