//! The name of a saved window picture (W-78), shared by the Windows client and Android.

/// The name, without the extension, of a saved window picture: `DeskMelt <window> 2026-11-05 17.30.12`, as the Mac client's
/// `DeskMelt <window> <date time>` but with dots in the time, which Windows file names allow (W-78). `when` is year, month,
/// day, hour, minute, second. The window's name is made safe for Windows and kept to 80 characters; without one it is left out.
pub fn picture_file_stem(name: &str, when: [u16; 6]) -> String {
    let [year, month, day, hour, minute, second] = when;
    let safe: String = name.trim().chars().map(|c| if c == '/' || c == '\\' { '_' } else { c }).take(80).collect();
    let label = if safe.trim().is_empty() { String::new() } else { format!("{} ", dm_core::transfer::windows_component(safe.trim())) };
    format!("DeskMelt {label}{year:04}-{month:02}-{day:02} {hour:02}.{minute:02}.{second:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_picture_is_named_after_its_window_and_the_time() {
        let when = [2026, 11, 5, 7, 3, 9];
        assert_eq!(picture_file_stem("Notes", when), "DeskMelt Notes 2026-11-05 07.03.09");
        // Characters a file name cannot hold, and a name that is too long.
        assert_eq!(picture_file_stem("a/b\\c: d?", when), "DeskMelt a_b_c_ d_ 2026-11-05 07.03.09");
        let long = picture_file_stem(&"あ".repeat(120), when);
        assert_eq!(long.chars().filter(|&c| c == 'あ').count(), 80);
        // No name: left out. A name Windows reserves is made safe.
        assert_eq!(picture_file_stem("  ", when), "DeskMelt 2026-11-05 07.03.09");
        assert_eq!(picture_file_stem("CON", when), "DeskMelt _CON 2026-11-05 07.03.09");
    }
}
