#!/usr/bin/env bash
# Builds Release iOS/iPadOS IPA artifacts for DeskMelt.
#
#   scripts/build-ios-release.sh [--unsigned] [--appstore]
#     (default)   build an unsigned Release IPA (Payload/DeskMelt.app) for sideloading
#     --unsigned  explicitly build the unsigned Release IPA (can be combined with --appstore)
#     --appstore  build a signed .xcarchive and App Store Connect / TestFlight IPA
#                 (requires Config/Local.xcconfig with DEVELOPMENT_TEAM and an Apple Distribution certificate)
#
# Note: Apple notarization (notarytool) is macOS-only and does not apply to iOS/iPadOS IPAs.
# Set DESKMELT_IOS_RELEASE_DIR to override the default output directory (dist/release/<version>/ios).
set -euo pipefail

script_dir="$(cd -P "$(dirname "$0")" >/dev/null 2>&1 && pwd)"
repo_dir="$(cd -P "$script_dir/.." >/dev/null 2>&1 && pwd)"

build_unsigned=0
build_appstore=0
for arg in "$@"; do
  case "$arg" in
    --unsigned) build_unsigned=1 ;;
    --appstore) build_appstore=1 ;;
    *) echo "Usage: scripts/build-ios-release.sh [--unsigned] [--appstore]" >&2; exit 2 ;;
  esac
done
if [[ "$build_unsigned" -eq 0 && "$build_appstore" -eq 0 ]]; then
  build_unsigned=1
fi

version="$(sed -n 's/^ *MARKETING_VERSION: *\(.*\)$/\1/p' "$repo_dir/project.yml" | head -n 1)"
[[ -n "$version" ]] || { echo "MARKETING_VERSION not found in project.yml" >&2; exit 1; }
dist_dir="${DESKMELT_IOS_RELEASE_DIR:-$repo_dir/dist/release/$version/ios}"
mkdir -p "$dist_dir"

xcodegen generate --spec "$repo_dir/project.yml" --quiet

if [[ "$build_unsigned" -eq 1 ]]; then
  derived_data="$HOME/Library/Caches/DeskMelt/iOS-Release-Unsigned-DerivedData"
  echo "== iOS/iPadOS Release (unsigned IPA)" >&2
  xcodebuild -project "$repo_dir/DeskMelt.xcodeproj" -scheme DeskMeltiOS -configuration Release \
    -destination 'generic/platform=iOS' -derivedDataPath "$derived_data" -quiet \
    CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO CODE_SIGN_IDENTITY= clean build

  app_path="$derived_data/Build/Products/Release-iphoneos/DeskMelt.app"
  [[ -d "$app_path" ]] || { echo "Built iOS app not found: $app_path" >&2; exit 1; }
  bundle_id="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$app_path/Info.plist")"
  [[ "$bundle_id" == "com.dmng.deskmelt.DeskMeltiOS" ]] || { echo "Unexpected bundle ID: $bundle_id" >&2; exit 1; }

  staging="$(mktemp -d "${TMPDIR:-/tmp}/deskmelt-ios-ipa.XXXXXX")"
  trap 'rm -rf "$staging"' EXIT
  mkdir -p "$staging/Payload"
  ditto --norsrc "$app_path" "$staging/Payload/DeskMelt.app"
  unsigned_ipa="$dist_dir/DeskMelt-$version-ios-ipados-unsigned.ipa"
  rm -f "$unsigned_ipa"
  ditto -c -k --norsrc --keepParent "$staging/Payload" "$unsigned_ipa"
  rm -rf "$staging"
  trap - EXIT

  python3 "$script_dir/build-paths.py" check "$unsigned_ipa"
  echo "== Unsigned IPA: $unsigned_ipa" >&2
fi

if [[ "$build_appstore" -eq 1 ]]; then
  local_xcconfig="$repo_dir/Config/Local.xcconfig"
  [[ -f "$local_xcconfig" ]] || {
    echo "App Store export requires Config/Local.xcconfig with DEVELOPMENT_TEAM (see Config/Local.xcconfig.example)." >&2
    exit 1
  }
  team_id="$(sed -n 's/^[[:space:]]*DEVELOPMENT_TEAM[[:space:]]*=[[:space:]]*\([A-Z0-9]\{10\}\).*$/\1/p' "$local_xcconfig" | head -n 1)"
  [[ -n "$team_id" ]] || {
    echo "Valid 10-character DEVELOPMENT_TEAM not found in Config/Local.xcconfig." >&2
    exit 1
  }
  # Captured first: `grep -q` closing the pipe early would fail the pipeline under pipefail.
  identities="$(security find-identity -v -p codesigning)"
  if ! grep -qE '"(Apple|iPhone) Distribution:' <<<"$identities"; then
    echo "App Store / TestFlight export requires an Apple Distribution certificate in your Keychain." >&2
    echo "Create one in Xcode (Settings -> Accounts -> Manage Certificates -> + -> Apple Distribution) and retry." >&2
    exit 1
  fi

  derived_data="$HOME/Library/Caches/DeskMelt/iOS-Release-AppStore-DerivedData"
  archive_path="$dist_dir/DeskMelt-$version-ios-ipados.xcarchive"
  rm -rf "$archive_path"
  echo "== iOS/iPadOS Release (App Store / TestFlight archive)" >&2
  xcodebuild -project "$repo_dir/DeskMelt.xcodeproj" -scheme DeskMeltiOS -configuration Release \
    -destination 'generic/platform=iOS' -derivedDataPath "$derived_data" \
    -archivePath "$archive_path" -allowProvisioningUpdates -quiet clean archive

  export_tmp="$(mktemp -d "${TMPDIR:-/tmp}/deskmelt-ios-export.XXXXXX")"
  trap 'rm -rf "$export_tmp"' EXIT
  export_plist="$export_tmp/ExportOptions.plist"
  # No symbols in the IPA: they hold this Mac's source paths. The archive keeps the dSYMs for crash reports.
  cat > "$export_plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>method</key>
  <string>app-store-connect</string>
  <key>destination</key>
  <string>export</string>
  <key>signingStyle</key>
  <string>automatic</string>
  <key>teamID</key>
  <string>${team_id}</string>
  <key>stripSwiftSymbols</key>
  <true/>
  <key>uploadSymbols</key>
  <false/>
</dict>
</plist>
PLIST
  xcodebuild -exportArchive -archivePath "$archive_path" -exportPath "$export_tmp/out" \
    -exportOptionsPlist "$export_plist" -allowProvisioningUpdates -quiet

  exported_ipa="$(find "$export_tmp/out" -maxdepth 1 -name '*.ipa' | head -n 1)"
  [[ -f "$exported_ipa" ]] || { echo "Exported App Store IPA not found" >&2; exit 1; }
  appstore_ipa="$dist_dir/DeskMelt-$version-ios-ipados-appstore.ipa"
  cp -f "$exported_ipa" "$appstore_ipa"
  rm -rf "$export_tmp"
  trap - EXIT

  python3 "$script_dir/build-paths.py" check "$appstore_ipa"
  echo "== App Store IPA: $appstore_ipa" >&2
  echo "== Archive: $archive_path" >&2
fi
