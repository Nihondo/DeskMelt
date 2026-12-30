//! The version information of the executable (MinGW only: the MSVC path has no resource compiler).

#[path = "../../build-support/windows_resources.rs"]
mod windows_resources;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=WINDRES");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        windows_resources::link("deskmelt-input-service", "DeskMelt Input Service", "");
    }
}
