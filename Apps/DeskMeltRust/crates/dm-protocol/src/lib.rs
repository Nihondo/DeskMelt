//! The DeskMelt wire format, compatible with `DMProtocol` in `Packages/DeskMeltKit`.
//!
//! Control messages are JSON in the shape Swift's synthesized `Codable` gives them; video, audio, file and game
//! controller packets are big-endian binary. `tests/golden.rs` decodes and re-encodes the files that the Swift tests write to
//! `Packages/DeskMeltKit/Tests/Fixtures/protocol`, so a change on either side fails until both agree.

mod control;
pub mod files;
mod frame;
pub mod gamepad;
mod geometry;
mod input;
mod packets;
mod serde_helpers;

pub use control::*;
pub use files::{FileItem, FileItemKind, FileOffer, FilePacket, FilePurpose, FileTransferOutcome};
pub use gamepad::GamepadPacket;
pub use frame::{FrameError, HEADER_SIZE, Kind, MAX_PAYLOAD_SIZE, WireMessage, decode, encode, parse_header};
pub use geometry::{Point, Rect, Size};
pub use input::{InputEvent, MouseButton, NormalizedPoint, Scroll};
pub use packets::{AudioCodecKind, AudioPacket, VideoCodec, VideoPacket};

// parity: P-protocol
/// `ProtocolVersion.current`: servers accept only clients with the same version.
pub const PROTOCOL_VERSION: u16 = 29;

/// `TransportDefaults.serverPort`.
pub const DEFAULT_SERVER_PORT: u16 = 47800;
