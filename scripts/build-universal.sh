#!/bin/zsh
# Builds Universal (arm64 + x86_64) binaries into dist/ for running on the Intel iMac.
# dist/ lives in the Dropbox folder, so the iMac receives the builds through Dropbox sync.
# Usage: scripts/build-universal.sh [Debug|Release]
set -euo pipefail

root=${0:A:h:h}
[[ ${1:-} == apps ]] && shift
configuration=${1:-Debug}
cache=~/Library/Caches/DeskMelt
dist=$root/dist

build_apps() {
    # The MCP server DeskMelt.app embeds in Contents/Helpers (debug build for a Debug configuration).
    DESKMELT_MCP_BINARY=$(zsh "$root/scripts/build-mcp-mac.sh" ${configuration:l})
    export DESKMELT_MCP_BINARY
    xcodegen generate --spec "$root/project.yml" --quiet
    # scheme:product — the client target builds DeskMelt.app.
    for pair in DeskMeltServer:DeskMeltServer DeskMeltClient:DeskMelt; do
        local scheme=${pair%%:*} product=${pair##*:}
        # ONLY_ACTIVE_ARCH=NO on the command line also applies to Swift package targets,
        # which ignore the project-level setting.
        xcodebuild -project "$root/DeskMelt.xcodeproj" -scheme $scheme \
            -configuration $configuration -destination 'generic/platform=macOS' -derivedDataPath $cache/DerivedData \
            -allowProvisioningUpdates ONLY_ACTIVE_ARCH=NO -quiet build
        if [[ $configuration == Release ]]; then
            python3 "$root/scripts/build-paths.py" check "$cache/DerivedData/Build/Products/$configuration/$product.app"
        fi
        rm -rf "$dist/$product.app"
        ditto "$cache/DerivedData/Build/Products/$configuration/$product.app" "$dist/$product.app"
    done
    # The client was DeskMeltClient.app before it was renamed.
    rm -rf "$dist/DeskMeltClient.app"
}

mkdir -p "$dist"
case $configuration in
    Debug|Release) build_apps ;;
    *) echo "usage: ${0:t} [Debug|Release]" >&2; exit 64 ;;
esac
echo "Built into $dist"
