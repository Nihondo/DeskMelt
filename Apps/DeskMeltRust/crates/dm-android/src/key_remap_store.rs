//! The key remapping rules of this device (A-44): the store moved to `dm_client_core::key_remap_store`, which the Windows client
//! shares (G-83 C, 2026-12-07). Kept here as a re-export so that `crate::key_remap_store::KeyRemapStore` still names it.

pub use dm_client_core::key_remap_store::KeyRemapStore;
