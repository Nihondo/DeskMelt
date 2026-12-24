//! Formatting helpers for Settings › About › System Information, shared by the Windows server and client.

/// Plain text copied when the user clicks the System Information copy button.
pub fn format_plain_text(header: &str, rows: &[(String, String)]) -> String {
    let mut lines = Vec::with_capacity(rows.len() + 1);
    lines.push(header.to_string());
    for (label, value) in rows {
        lines.push(format!("{label}: {value}"));
    }
    lines.join("\n")
}

/// Human-readable Windows OS and architecture line (for example `Windows 11 24H2 (26100) · x64`).
pub fn format_windows_os(build: Option<u32>, display_version: Option<&str>, arch: &str) -> String {
    let arch_label = match arch {
        "x86_64" => "x64",
        "aarch64" => "ARM64",
        "x86" => "x86",
        other => other,
    };
    let os = match build {
        Some(build) => {
            let major = if build >= 22000 { "Windows 11" } else { "Windows 10" };
            match display_version.map(str::trim).filter(|value| !value.is_empty()) {
                Some(release) => format!("{major} {release} ({build})"),
                None => format!("{major} ({build})"),
            }
        }
        None => "Windows".to_string(),
    };
    format!("{os} · {arch_label}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_windows_11_and_10_with_architecture() {
        assert_eq!(format_windows_os(Some(26100), Some("24H2"), "x86_64"), "Windows 11 24H2 (26100) · x64");
        assert_eq!(format_windows_os(Some(22631), Some("23H2"), "aarch64"), "Windows 11 23H2 (22631) · ARM64");
        assert_eq!(format_windows_os(Some(19045), None, "x86_64"), "Windows 10 (19045) · x64");
        assert_eq!(format_windows_os(Some(19045), Some("  "), "x86_64"), "Windows 10 (19045) · x64");
        assert_eq!(format_windows_os(None, None, "x86_64"), "Windows · x64");
    }

    #[test]
    fn formats_plain_text_for_clipboard() {
        let rows = vec![("OS".into(), "Windows 11 (26100) · x64".into()), ("GPU".into(), "Test GPU".into())];
        assert_eq!(
            format_plain_text("DeskMelt 0.9.0 (Protocol 26)", &rows),
            "DeskMelt 0.9.0 (Protocol 26)\nOS: Windows 11 (26100) · x64\nGPU: Test GPU"
        );
    }
}
