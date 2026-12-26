//! Gives the Windows executable its version information (MinGW only, since the MSVC path has no resource compiler).
#[path = "../../build-support/windows_resources.rs"]
mod windows_resources;

fn main() {
    println!("cargo:rerun-if-env-changed=WINDRES");
    let target = |name: &str| std::env::var(format!("CARGO_CFG_TARGET_{name}")).unwrap_or_default();
    if target("OS") == "windows" && target("ENV") != "msvc" {
        windows_resources::link("deskmelt-mcp", "DeskMelt MCP Server", "");
    }
}
