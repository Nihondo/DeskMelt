//! The kind of machine a server is, for the Kotlin side: its icon and the "Close on Mac / Windows" wording. The saved
//! server list keeps its own `serverPlatform` text; this is only what the records hand to Kotlin.
use dm_protocol::ServerPlatform;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ServerKind {
    /// Not known yet: a saved server never reached, or a connection before the server has answered.
    Unknown,
    Mac,
    Windows,
}

impl From<Option<ServerPlatform>> for ServerKind {
    fn from(platform: Option<ServerPlatform>) -> Self {
        match platform {
            Some(ServerPlatform::MacOs) => Self::Mac,
            Some(ServerPlatform::Windows) => Self::Windows,
            None => Self::Unknown,
        }
    }
}
