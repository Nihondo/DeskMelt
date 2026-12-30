#!/bin/bash
# Makes the installer of the Windows server or client (packaging/windows/deskmelt.nsi) from executables that are already
# built (scripts/build-windows.sh), and signed if they are to be. Adds WinSparkle.dll, which updates the installed app.
# Runs on macOS (brew install makensis) and Linux (apt-get install nsis).
# Usage: scripts/build-windows-installer.sh server|client FOLDER_OF_EXECUTABLES OUTPUT.exe
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
product=${1:-} files=${2:-} output=${3:-}
case $product in
    server) name="DeskMelt Server" executables=(deskmelt-server.exe deskmelt-input-service.exe) ;;
    client) name="DeskMelt" executables=(deskmelt.exe deskmelt-mcp.exe) ;;
    *) echo "usage: $0 server|client FOLDER_OF_EXECUTABLES OUTPUT.exe" >&2; exit 2 ;;
esac
[[ -n $files && -n $output ]] || { echo "usage: $0 server|client FOLDER_OF_EXECUTABLES OUTPUT.exe" >&2; exit 2; }

# Updating WinSparkle: change the version and the hash of the release's zip, and scripts/licenses/WinSparkle.txt.
winsparkle=0.9.4
winsparkle_sha256=6037df37fc263bd1650a1c4949681a9d40ffe991d01f35892a406cb5d103c976

# makensis works in the folder of its script.
output=$(cd "$(dirname "$output")" && pwd)/$(basename "$output")
work=$(mktemp -d)
mkdir "$work/files"
trap 'rm -f "$work"/*.zip "$work"/files/*; rmdir "$work/files" "$work"' EXIT
sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }

cache=${DESKMELT_WINSPARKLE_CACHE:-${XDG_CACHE_HOME:-$HOME/Library/Caches}/DeskMelt/winsparkle}
archive=$cache/WinSparkle-$winsparkle.zip
if [[ ! -f $archive || $(sha256 "$archive") != "$winsparkle_sha256" ]]; then
    mkdir -p "$cache"
    curl --fail --silent --show-error --location --output "$work/WinSparkle.zip" \
        "https://github.com/vslavik/winsparkle/releases/download/v$winsparkle/WinSparkle-$winsparkle.zip"
    [[ $(sha256 "$work/WinSparkle.zip") == "$winsparkle_sha256" ]] || { echo "WinSparkle-$winsparkle.zip has another SHA-256" >&2; exit 1; }
    mv -f "$work/WinSparkle.zip" "$archive"
fi

unzip -q -j "$archive" "WinSparkle-$winsparkle/x64/Release/WinSparkle.dll" -d "$work/files"
for executable in "${executables[@]}"; do cp "$files/$executable" "$work/files/"; done

version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Apps/DeskMeltRust/Cargo.toml" | head -n 1)
version=${DESKMELT_INSTALLER_VERSION:-$version}
options=("-DNAME=$name" "-DEXE=${executables[0]}" "-DVERSION=$version" "-DFILES=$work/files" "-DROOT=$root" "-DOUTPUT=$output")
case $product in
    server) options+=("-DSERVICE=deskmelt-input-service.exe") ;;
    client) options+=("-DMCP=deskmelt-mcp.exe") ;;
esac
makensis -V2 -WX "${options[@]}" "$root/packaging/windows/deskmelt.nsi"
echo "Built $output"
