#!/bin/bash
set -euo pipefail
# Opens a disposable foreground window and sends one key. Requires an unlocked desktop.
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SERVER="${DESKMELT_SMOKE_SERVER:-$HOME/Applications/DeskMeltServer.app}"
if [ "${1:-}" = "--forget-credentials" ] && [ "$#" -eq 1 ]; then
  exec python3 "$ROOT/scripts/macos_smoke_credentials.py" "$ROOT/scripts/run-macos-desktop-smoke.sh" "$SERVER" --forget-credentials
fi
if [ "$#" -ne 0 ]; then echo "Usage: $0 [--forget-credentials]" >&2; exit 1; fi
[ -x "$SERVER/Contents/MacOS/DeskMeltServer" ] || { echo "Server app not found: $SERVER" >&2; exit 1; }
codesign --verify --strict "$SERVER" || { echo 'Server signature is invalid.' >&2; exit 1; }
if [ "${DESKMELT_SMOKE_MANAGED:-}" != 1 ]; then
  exec python3 "$ROOT/scripts/macos_smoke_credentials.py" "$ROOT/scripts/run-macos-desktop-smoke.sh" "$SERVER"
fi
WORK="$(mktemp -d "${TMPDIR:-/tmp}/deskmelt-desktop-smoke.XXXXXXXX")"
INSTANCE="$DESKMELT_SMOKE_INSTANCE"
if [[ ! "$INSTANCE" =~ ^smoke-autotest-[0-9A-F]{8}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{12}$ ]]; then
  echo 'Invalid smoke-test instance.' >&2
  rm -rf "$WORK"
  exit 1
fi
SUITE="com.dmng.deskmelt.DeskMeltServer.$INSTANCE"
DEFAULTS_CREATED=0
cleanup() {
  STATUS=$?
  if [ -f "$WORK/server.pid" ]; then
    PID="$(cat "$WORK/server.pid")"
    case "$PID" in
      ''|*[!0-9]*) ;;
      *) COMMAND="$(ps -p "$PID" -o command= 2>/dev/null || true)"
         case "$COMMAND" in *"--instance $INSTANCE"*) kill "$PID" 2>/dev/null || true ;; esac ;;
    esac
  fi
  if [ "$DEFAULTS_CREATED" = 1 ] && ! defaults delete "$SUITE" >/dev/null 2>&1; then
    echo "Failed to remove test defaults: $SUITE" >&2
    STATUS=1
  fi
  rm -rf "$WORK" || STATUS=1
  exit "$STATUS"
}
trap cleanup EXIT
APP="$WORK/SmokeFixture.app/Contents"
mkdir -p "$APP/MacOS"
cat > "$APP/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>org.deskmelt.smokefixture</string>
<key>CFBundleExecutable</key><string>SmokeFixture</string>
<key>CFBundleName</key><string>DeskMelt Smoke Fixture</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
PLIST
xcrun swiftc "$ROOT/Tests/SmokeFixture/main.swift" -o "$APP/MacOS/SmokeFixture"
SERVER_ID="$(uuidgen)"
# The chosen port is rechecked by matching the server ID in helloAck before any window is targeted.
PORT="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()')"
defaults write "$SUITE" serverID -string "$SERVER_ID"
DEFAULTS_CREATED=1
cd "$ROOT"
xcodegen generate
xcodebuild -quiet -project DeskMelt.xcodeproj -scheme DeskMeltServer -destination 'platform=macOS' \
  -derivedDataPath "$WORK/Derived" CODE_SIGNING_ALLOWED=NO build-for-testing
TEST_RUN="$(find "$WORK/Derived/Build/Products" -maxdepth 1 -name '*.xctestrun' -print -quit)"
[ -n "$TEST_RUN" ] || { echo 'No xctestrun file was generated.' >&2; exit 1; }
python3 - "$TEST_RUN" "$APP/MacOS/SmokeFixture" "$SERVER" "$INSTANCE" "$PORT" "$SERVER_ID" "$WORK/server.pid" <<'PYTHON'
import os
import plistlib
import sys
path, fixture, server, instance, port, server_id, pid_path = sys.argv[1:]
pairing = os.environ["DESKMELT_SMOKE_PAIRING"]
with open(path, 'rb') as f:
    plan = plistlib.load(f)
variables = plan['DeskMeltServerTests'].setdefault('EnvironmentVariables', {})
variables.update(DESKMELT_DESKTOP_SMOKE='1', DESKMELT_SMOKE_FIXTURE_PATH=fixture,
                 DESKMELT_SMOKE_SERVER=server, DESKMELT_SMOKE_INSTANCE=instance,
                 DESKMELT_SMOKE_PORT=port, DESKMELT_SMOKE_SERVER_ID=server_id,
                 DESKMELT_SMOKE_CODE=pairing, DESKMELT_SMOKE_PID_PATH=pid_path)
with open(path, 'wb') as f:
    plistlib.dump(plan, f)
PYTHON
xcodebuild -xctestrun "$TEST_RUN" -destination 'platform=macOS' \
  -resultBundlePath "$WORK/Smoke.xcresult" -only-testing:DeskMeltServerTests/DesktopSmokeTests test-without-building
xcrun xcresulttool get test-results summary --path "$WORK/Smoke.xcresult" --compact > "$WORK/summary.json"
python3 - "$WORK/summary.json" <<'PYTHON'
import json
import sys
with open(sys.argv[1]) as f:
    summary = json.load(f)
if summary.get('passedTests') != 1 or summary.get('skippedTests') or summary.get('failedTests'):
    print('Desktop smoke test did not pass (it may have been skipped).', file=sys.stderr)
    sys.exit(2)
print('Desktop smoke test passed.')
PYTHON
