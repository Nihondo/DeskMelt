//! The resources of the Windows executables, for their build scripts (`#[path]`): the version information, which the
//! code signing requires (`.signpath/executables.xml` checks it), and what a build script adds to it. MinGW only: the
//! MSVC path has no resource compiler.
use std::path::PathBuf;
use std::process::Command;

/// Compiles `resources` (lines of a resource script) with the version information and links them into `binary`.
/// `description` is the name that Windows shows for the program, for example in the Task Manager.
pub fn link(binary: &str, description: &str, resources: &str) {
    let output = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let script = output.join("resources.rc");
    let object = output.join("resources.o");
    std::fs::write(&script, format!("{resources}{}", version_information(binary, description))).unwrap();
    let tool = std::env::var("WINDRES").unwrap_or_else(|_| "x86_64-w64-mingw32-windres".into());
    let status = Command::new(tool)
        .arg(&script)
        .arg("-O")
        .arg("coff")
        .arg("-o")
        .arg(&object)
        .status()
        .expect("MinGW windres is required");
    assert!(status.success(), "could not compile the resources");
    println!("cargo:rustc-link-arg-bin={binary}={}", object.display());
}

/// The product name and version are the same in every executable and installer (`packaging/windows/deskmelt.nsi`).
fn version_information(binary: &str, description: &str) -> String {
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let part = |name: &str| std::env::var(format!("CARGO_PKG_VERSION_{name}")).unwrap();
    let numbers = format!("{},{},{},0", part("MAJOR"), part("MINOR"), part("PATCH"));
    // 0x40004 = VOS_NT_WINDOWS32, 1 = VFT_APP, 0x0409 / 1200 = English (United States) in Unicode.
    format!(
        r#"1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "{description}"
      VALUE "FileVersion", "{version}"
      VALUE "LegalCopyright", "MIT License"
      VALUE "OriginalFilename", "{binary}.exe"
      VALUE "ProductName", "DeskMelt"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0409, 1200
  END
END
"#
    )
}
