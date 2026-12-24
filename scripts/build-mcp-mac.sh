#!/bin/zsh
# Builds the Universal (arm64 + x86_64) macOS deskmelt-mcp helper that DeskMelt.app embeds in Contents/Helpers.
# Prints the path of the binary on stdout (everything else goes to stderr), so callers can export it:
#   export DESKMELT_MCP_BINARY=$(scripts/build-mcp-mac.sh release)
# Needs: brew install rustup; rustup target add aarch64-apple-darwin x86_64-apple-darwin
# Usage: scripts/build-mcp-mac.sh [release|debug]   (release by default)
set -euo pipefail

root=${0:A:h:h}
profile=${1:-release}
[[ $profile == release || $profile == debug ]] || { echo "usage: ${0:t} [release|debug]" >&2; exit 64; }
export CARGO_TARGET_DIR=~/Library/Caches/DeskMelt/cargo
# Homebrew's own rustc has only the host standard library; rustup's toolchain has every installed target.
export PATH=/opt/homebrew/opt/rustup/bin:$PATH
output=~/Library/Caches/DeskMelt/mcp/$profile
flags=(--locked -p deskmelt-mcp --bin deskmelt-mcp)
[[ $profile == release ]] && flags+=(--release)

targets=(aarch64-apple-darwin x86_64-apple-darwin)
installed=$(rustup target list --installed)
for target in $targets; do
    [[ $installed == *$target* ]] || { echo "missing Rust target: rustup target add $target" >&2; exit 1; }
done
for target in $targets; do
    (cd "$root/Apps/DeskMeltRust" && python3 "$root/scripts/build-paths.py" rust -- cargo build $flags --target $target) >&2
done

mkdir -p "$output"
lipo -create -output "$output/deskmelt-mcp" \
    "$CARGO_TARGET_DIR/aarch64-apple-darwin/$profile/deskmelt-mcp" \
    "$CARGO_TARGET_DIR/x86_64-apple-darwin/$profile/deskmelt-mcp" >&2
archs=$(lipo -archs "$output/deskmelt-mcp")
[[ $archs == *arm64* && $archs == *x86_64* ]] || { echo "deskmelt-mcp is not Universal: $archs" >&2; exit 1; }
# A debug build keeps the object files' absolute paths in its debug map (N_OSO), which no path remapping rewrites:
# only a release build, the one that is distributed, is checked (as build-universal.sh checks only Release).
if [[ $profile == release ]]; then
    python3 "$root/scripts/build-paths.py" check "$output/deskmelt-mcp" >&2
fi
echo "$output/deskmelt-mcp"
