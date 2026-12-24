#!/usr/bin/env bash
# Builds Universal Release copies of DeskMelt.app and DeskMelt Server signed with Developer ID (Hardened Runtime),
# archives them for deployment, and with --notarize also notarizes and staples them for distribution.
# Output: dist/release/<version>/ (dist/ is git-ignored). The Windows server is built by scripts/build-windows.sh.
# Usage: scripts/release_app.sh [--notarize]
# Set DESKMELT_RELEASE_DIR to a new absolute directory to override the versioned output (used by deploy-all.sh).
set -euo pipefail

script_dir="$(cd -P "$(dirname "$0")" >/dev/null 2>&1 && pwd)"
repo_dir="$(cd -P "$script_dir/.." >/dev/null 2>&1 && pwd)"
credentials_path="${DESKMELT_RELEASE_CONFIG:-$script_dir/release_credentials.sh}"
derived_data="$HOME/Library/Caches/DeskMelt/Release-DerivedData"

notarize=0
for arg in "$@"; do
  case "$arg" in
    --notarize) notarize=1 ;;
    *) echo "Usage: scripts/release_app.sh [--notarize]" >&2; exit 2 ;;
  esac
done

if [[ ! -f "$credentials_path" ]]; then
  echo "release credentials file not found: $credentials_path" >&2
  if [[ -n "${DESKMELT_RELEASE_CONFIG:-}" ]]; then
    echo "check the path set in DESKMELT_RELEASE_CONFIG: $credentials_path" >&2
  else
    echo "copy scripts/release_credentials.sh.example to scripts/release_credentials.sh and set its values" >&2
  fi
  exit 1
fi

# shellcheck source=/dev/null
source "$credentials_path"

identity="${DESKMELT_SIGNING_IDENTITY:?set DESKMELT_SIGNING_IDENTITY to a Developer ID Application identity}"
if [[ "$notarize" -eq 1 ]]; then
  profile="${DESKMELT_NOTARY_PROFILE:?set DESKMELT_NOTARY_PROFILE to a notarytool keychain profile}"
fi
version="$(sed -n 's/^ *MARKETING_VERSION: *\(.*\)$/\1/p' "$repo_dir/project.yml" | head -n 1)"
[[ -n "$version" ]] || { echo "MARKETING_VERSION not found in project.yml" >&2; exit 1; }
dist_dir="${DESKMELT_RELEASE_DIR:-$repo_dir/dist/release/$version}"
[[ ! -e "$dist_dir" ]] || { echo "remove or archive existing $dist_dir first" >&2; exit 1; }
mkdir -p "$dist_dir"

# The MCP server DeskMelt.app embeds in Contents/Helpers (project.yml, "Embed MCP Helper" signs it into the bundle).
DESKMELT_MCP_BINARY="$(zsh "$script_dir/build-mcp-mac.sh" release)"
export DESKMELT_MCP_BINARY

xcodegen generate --spec "$repo_dir/project.yml" --quiet
# scheme:product — the client target builds DeskMelt.app.
products=()
for pair in DeskMeltServer:DeskMeltServer DeskMeltClient:DeskMelt; do
  scheme="${pair%%:*}" product="${pair##*:}"
  # Clean: a stale protocol version once survived an incremental build. ONLY_ACTIVE_ARCH=NO on the command line also
  # applies to Swift package targets. Every target, the embedded DeskMeltProxy template too, is signed with the
  # Developer ID identity and a secure timestamp. Xcode injects get-task-allow (which notarization rejects) even into
  # Release builds unless base entitlements are off; Release builds have no debug dylib.
  xcodebuild -project "$repo_dir/DeskMelt.xcodeproj" -scheme "$scheme" -configuration Release \
    -destination 'generic/platform=macOS' -derivedDataPath "$derived_data" -quiet \
    ONLY_ACTIVE_ARCH=NO CODE_SIGN_STYLE=Manual CODE_SIGN_IDENTITY="$identity" PROVISIONING_PROFILE_SPECIFIER= \
    CODE_SIGN_INJECT_BASE_ENTITLEMENTS=NO OTHER_CODE_SIGN_FLAGS=--timestamp clean build
  ditto --norsrc "$derived_data/Build/Products/Release/$product.app" "$dist_dir/$product.app"
  products+=("$product")
done

for product in "${products[@]}"; do
  app_path="$dist_dir/$product.app"
  codesign --verify --deep --strict --verbose=2 "$app_path"
  executable="$app_path/Contents/MacOS/$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$app_path/Contents/Info.plist")"
  archs="$(lipo -archs "$executable")"
  [[ "$archs" == *arm64* && "$archs" == *x86_64* ]] || { echo "$product is not Universal: $archs" >&2; exit 1; }
  # Captured first: `grep -q` closing the pipe early would fail the pipeline under pipefail and hide a match.
  entitlements="$(codesign -d --entitlements - "$app_path" 2>/dev/null || true)"
  if [[ "$entitlements" == *get-task-allow* ]]; then
    echo "$product has the get-task-allow entitlement, which notarization rejects" >&2
    exit 1
  fi
  # The "Sign Sparkle Helpers" build phase (project.yml) signs these; Sparkle ships them with an ad-hoc signature.
  sparkle="$app_path/Contents/Frameworks/Sparkle.framework"
  team="$(codesign -dv "$app_path" 2>&1 | sed -n 's/^TeamIdentifier=//p')"
  for item in "$sparkle" "$sparkle/Versions/B/Autoupdate" "$sparkle/Versions/B/Updater.app" \
    "$sparkle/Versions/B/XPCServices/Installer.xpc" "$sparkle/Versions/B/XPCServices/Downloader.xpc"; do
    codesign --verify --strict --verbose=2 "$item"
    item_signature="$(codesign -dvv "$item" 2>&1)"
    [[ "$item_signature" == *"TeamIdentifier=$team"* && "$item_signature" == *"flags="*"runtime"* && "$item_signature" == *"Timestamp="* ]] \
      || { echo "$product: not signed for notarization: $item" >&2; exit 1; }
  done
  if [[ "$product" == DeskMelt ]]; then
    helper="$app_path/Contents/Helpers/deskmelt-mcp"
    [[ -x "$helper" ]] || { echo "$product has no embedded MCP helper: $helper" >&2; exit 1; }
    helper_archs="$(lipo -archs "$helper")"
    [[ "$helper_archs" == *arm64* && "$helper_archs" == *x86_64* ]] || { echo "MCP helper is not Universal: $helper_archs" >&2; exit 1; }
    codesign --verify --strict --verbose=2 "$helper"
    # Captured first: `grep -q` closing the pipe early would fail the pipeline under pipefail.
    helper_signature="$(codesign -dv "$helper" 2>&1)"
    [[ "$helper_signature" == *"flags="*"(runtime)"* ]] || { echo "MCP helper lacks the Hardened Runtime, which notarization requires" >&2; exit 1; }
    helper_entitlements="$(codesign -d --entitlements - "$helper" 2>/dev/null || true)"
    if [[ "$helper_entitlements" == *get-task-allow* ]]; then
      echo "MCP helper has the get-task-allow entitlement, which notarization rejects" >&2
      exit 1
    fi
  fi
done

python3 "$script_dir/build-paths.py" check "$dist_dir/DeskMelt.app" "$dist_dir/DeskMeltServer.app"

if [[ "$notarize" -eq 1 ]]; then
  # One submission for both apps (a folder of copies, zipped); each app is stapled and zipped on its own afterwards.
  submission="$dist_dir/notarization.zip"
  staging="$dist_dir/notarization"
  mkdir -p "$staging"
  for product in "${products[@]}"; do ditto --norsrc "$dist_dir/$product.app" "$staging/$product.app"; done
  ditto -c -k --norsrc "$staging" "$submission"
  rm -rf "$staging"
  result="$(xcrun notarytool submit "$submission" --keychain-profile "$profile" --wait --output-format json)"
  echo "$result"
  status="$(plutil -extract status raw -o - - <<<"$result")"
  if [[ "$status" != "Accepted" ]]; then
    submission_id="$(plutil -extract id raw -o - - <<<"$result")"
    xcrun notarytool log "$submission_id" --keychain-profile "$profile" >&2 || true
    echo "notarization ended with status $status" >&2
    exit 1
  fi
  rm -f "$submission"

  for product in "${products[@]}"; do
    app_path="$dist_dir/$product.app"
    xcrun stapler staple "$app_path"
    xcrun stapler validate "$app_path"
    spctl --assess --type execute --verbose=4 "$app_path"
    ditto -c -k --norsrc --keepParent "$app_path" "$dist_dir/$product-$version-macos.zip"
  done
  echo "notarized and archived into $dist_dir" >&2
else
  for product in "${products[@]}"; do
    app_path="$dist_dir/$product.app"
    ditto -c -k --norsrc --keepParent "$app_path" "$dist_dir/$product-$version-macos.zip"
  done
  echo "built, signed, and archived into $dist_dir (skipped notarization; pass --notarize to notarize and staple for distribution)" >&2
fi
