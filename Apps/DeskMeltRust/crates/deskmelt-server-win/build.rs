//! Activate modern native controls in the GUI executable, for both supported Windows toolchains, and (MinGW only, since
//! the MSVC path has no resource compiler) give the executable its icon.
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=resources/deskmelt.ico");
    println!("cargo:rerun-if-env-changed=WINDRES");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("app.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bin=deskmelt-server=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bin=deskmelt-server=/MANIFESTINPUT:{}", manifest.display());
    } else {
        let output = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let resource = output.join("manifest.rc");
        let object = output.join("manifest.o");
        let path = |path: &PathBuf| path.display().to_string().replace('\\', "/");
        let icon = manifest.with_file_name("resources").join("deskmelt.ico");
        // The first icon group (the lowest ID) is the one Explorer shows for the exe.
        std::fs::write(&resource, format!("1 24 \"{}\"\n1 ICON \"{}\"\n", path(&manifest), path(&icon))).unwrap();
        let tool = std::env::var("WINDRES").unwrap_or_else(|_| "x86_64-w64-mingw32-windres".into());
        let status = Command::new(tool)
            .arg(&resource)
            .arg("-O")
            .arg("coff")
            .arg("-o")
            .arg(&object)
            .status()
            .expect("MinGW windres is required");
        assert!(status.success(), "could not compile the manifest and icon resources");
        println!("cargo:rustc-link-arg-bin=deskmelt-server={}", object.display());
    }
}
