//! `DMProtocol/FileTransferTypes.swift` and `FilePacket.swift` (protocol 16): file transfer by drag and drop.

use serde::{Deserialize, Serialize};

use crate::frame::{FrameError, Reader, Writer};
use crate::input::NormalizedPoint;

/// The largest `data` a sender puts in one `FilePacket`.
pub const MAX_CHUNK_SIZE: usize = 64 << 10;
pub const MAX_ITEMS: usize = 100_000;
pub const MAX_PATH_COMPONENTS: usize = 64;
/// Transfer IDs the client and the server pick from, so that an ID is never in use in both directions.
pub const CLIENT_IDS: std::ops::RangeInclusive<u32> = 1..=0x7FFF_FFFF;
pub const SERVER_IDS: std::ops::RangeInclusive<u32> = 0x8000_0000..=u32::MAX;

/// One entry of a transfer. `relative_path` is `/`-separated and relative; check it with
/// `dm_core::transfer::components` before using it as a path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileItem {
    pub relative_path: String,
    pub kind: FileItemKind,
    pub size: u64,
    /// Seconds since 1970, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_at: Option<i64>,
    pub is_executable: bool,
}

impl FileItem {
    pub fn is_file(&self) -> bool {
        matches!(self.kind, FileItemKind::File {})
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileItemKind {
    File {},
    Directory {},
    /// A relative link that stays inside the transferred tree.
    Symlink { target: String },
}

/// What the receiver does with the files once they have arrived.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum FilePurpose {
    Drop {
        #[serde(rename = "streamID")]
        stream_id: u32,
        position: NormalizedPoint,
    },
    Save {},
    DragOut {
        #[serde(rename = "dragID")]
        drag_id: u32,
    },
    /// The PNG taken for `ControlMessage::RequestScreenshot`.
    Screenshot {
        #[serde(rename = "requestID")]
        request_id: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileOffer {
    #[serde(rename = "transferID")]
    pub transfer_id: u32,
    pub items: Vec<FileItem>,
    pub total_bytes: u64,
    pub purpose: FilePurpose,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum FileTransferOutcome {
    Dropped {},
    Saved { folder_name: String },
    Received {},
    Failed { reason: String },
    Cancelled {},
}

/// A piece of a file: `transferID u32 | itemIndex u32 | offset u64 | data`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilePacket {
    pub transfer_id: u32,
    pub item_index: u32,
    pub offset: u64,
    pub data: Vec<u8>,
}

impl FilePacket {
    pub(crate) fn encode_into(&self, writer: &mut Writer) {
        writer.u32(self.transfer_id);
        writer.u32(self.item_index);
        writer.u64(self.offset);
        writer.bytes(&self.data);
    }

    pub(crate) fn decode(payload: &[u8]) -> Result<Self, FrameError> {
        let mut reader = Reader::new(payload);
        let transfer_id = reader.u32()?;
        let item_index = reader.u32()?;
        let offset = reader.u64()?;
        Ok(Self { transfer_id, item_index, offset, data: reader.remaining().to_vec() })
    }
}
