#!/bin/zsh
# Cross-builds the Windows server, client, MCP server or input service (W-136) (x86_64-pc-windows-gnu, MinGW-w64) into dist/ by default.
# The executable needs no MinGW DLLs (only system DLLs and the Universal CRT of Windows 10 and later).
# Needs: brew install rustup mingw-w64; rustup target add x86_64-pc-windows-gnu
# Usage: scripts/build-windows.sh [debug|release] [server|client|mcp|input-service]   (server by default)
# Set DESKMELT_WINDOWS_DIST to override the output directory (deploy-all.sh uses a cache outside Dropbox).
set -euo pipefail

root=${0:A:h:h}
profile=${1:-release}
product=${2:-server}
[[ $product == (server|client|mcp|input-service) ]] || { echo "unknown product: $product (server, client, mcp or input-service)" >&2; exit 2; }
target=x86_64-pc-windows-gnu
dist=${DESKMELT_WINDOWS_DIST:-$root/dist}
export CARGO_TARGET_DIR=~/Library/Caches/DeskMelt/cargo
# Homebrew's own rustc has no Windows standard library; rustup's toolchain does.
export PATH=/opt/homebrew/opt/rustup/bin:$PATH
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc

package=deskmelt-$product
[[ $product == (mcp|input-service) ]] || package+=-win
bin=deskmelt-$product
[[ $product == client ]] && bin=deskmelt
flags=(--target $target -p $package --bin $bin)
[[ $profile == release ]] && flags+=(--release)
(cd "$root/Apps/DeskMeltRust" && python3 "$root/scripts/build-paths.py" rust -- cargo build $flags)

mkdir -p "$dist"
output=$CARGO_TARGET_DIR/$target/$profile
python3 "$root/scripts/build-paths.py" check "$output/$bin.exe"
cp "$output/$bin.exe" "$dist/"
echo "Built into $dist:"
ls -1 "$dist"
