//! Activate modern native controls in the GUI executable, for both supported Windows toolchains, and (MinGW only, since
//! the MSVC path has no resource compiler) give the executable its icon and version information.
use std::path::PathBuf;

#[path = "../../build-support/windows_resources.rs"]
mod windows_resources;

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
        let path = |path: &PathBuf| path.display().to_string().replace('\\', "/");
        let icon = manifest.with_file_name("resources").join("deskmelt.ico");
        // The first icon group (the lowest ID) is the one Explorer shows for the exe.
        let resources = format!("1 24 \"{}\"\n1 ICON \"{}\"\n", path(&manifest), path(&icon));
        windows_resources::link("deskmelt-server", "DeskMelt Server", &resources);
    }
}
