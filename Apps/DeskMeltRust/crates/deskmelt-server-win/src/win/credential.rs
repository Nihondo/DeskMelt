//! The pairing code in Windows Credential Manager (`KeychainStore` on the Mac): a generic credential of the signed-in
//! user, readable by their processes only. Reading and writing are `dm_win::credential`, shared with the client.

fn target(instance: &str) -> String {
    format!("DeskMelt/{instance}/pairingCode")
}

pub fn read_pairing_code(instance: &str) -> Option<String> {
    dm_win::credential::read(&target(instance))
}

pub fn write_pairing_code(instance: &str, code: &str) -> windows::core::Result<()> {
    dm_win::credential::write(&target(instance), "DeskMelt Server", code)
}

/// The saved code, or a new one saved now.
pub fn pairing_code(instance: &str) -> String {
    if let Some(code) = read_pairing_code(instance) {
        return code;
    }
    let code = dm_core::pairing::generate();
    if let Err(error) = write_pairing_code(instance, &code) {
        eprintln!("cannot save the pairing code: {error}");
    }
    code
}
