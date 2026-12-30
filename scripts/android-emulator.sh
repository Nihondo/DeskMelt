#!/usr/bin/env bash
# The Android emulator for the Android client (A-01), kept on the external SSD.
#
#   scripts/android-emulator.sh start [--headless]   start the AVD and wait until it has booted
#   scripts/android-emulator.sh stop
#   scripts/android-emulator.sh status               devices, and whether the SSD is there
#   scripts/android-emulator.sh install              build the debug APK and install it on the emulator
#
# The system image (about 8 GB) and the AVD live on the SSD, reached through the symlink
# ~/Library/Caches/DeskMelt/android-ssd (no spaces in the path: the tools do not like them). The SDK's `system-images`
# is a symlink to the image directory there. Without the SSD nothing here works, and the script says so.
# Clearing ~/Library/Caches removes the symlink, so every command except `stop` makes it again when it is missing. The
# folder on the SSD comes from DESKMELT_ANDROID_SSD, or android-emulator.storage in Config/LiveTest.local.json.
# Use a physical device for checks that depend on its hardware.
# Set DESKMELT_AVD to use another AVD (default dm33: Android 13, arm64, Pixel 6).
set -euo pipefail

cd "$(dirname "$0")/.."

export JAVA_HOME="${JAVA_HOME:-/opt/homebrew/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home}"
export ANDROID_HOME="${ANDROID_HOME:-/opt/homebrew/share/android-commandlinetools}"
SSD_LINK="$HOME/Library/Caches/DeskMelt/android-ssd"
SSD_DIR="${DESKMELT_ANDROID_SSD:-$(python3 -I scripts/testlib/lab.py android-emulator storage)}"
export ANDROID_AVD_HOME="$SSD_LINK/avd"
AVD="${DESKMELT_AVD:-dm33}"
SERIAL="emulator-5554"
ADB="$ANDROID_HOME/platform-tools/adb"
EMULATOR="$ANDROID_HOME/emulator/emulator"

# Replaces a missing or outdated symlink, never a real file or folder.
ensure_ssd_link() {
    if [ -z "$SSD_DIR" ] || [ ! -d "$SSD_DIR" ] || [ "$(readlink "$SSD_LINK" || true)" = "$SSD_DIR" ]; then return; fi
    if [ -e "$SSD_LINK" ] && [ ! -L "$SSD_LINK" ]; then
        echo "$SSD_LINK is not a symlink; move it away first." >&2
        exit 1
    fi
    mkdir -p "$(dirname "$SSD_LINK")"
    ln -sfn "$SSD_DIR" "$SSD_LINK"
    echo "Linked $SSD_LINK -> $SSD_DIR"
}

require_ssd() {
    ensure_ssd_link
    if [ ! -d "$SSD_LINK/avd" ] || [ ! -d "$SSD_LINK/system-images" ]; then
        if [ -z "$SSD_DIR" ]; then
            echo "Set DESKMELT_ANDROID_SSD, or android-emulator.storage in Config/LiveTest.local.json." >&2
        fi
        echo "The SSD with the emulator is not there ($SSD_LINK -> $(readlink "$SSD_LINK" 2>/dev/null || echo '?')). Connect it first." >&2
        exit 1
    fi
}

is_running() {
    "$ADB" devices 2>/dev/null | grep -q "^$SERIAL[[:space:]]*device"
}

case "${1:-}" in
    start)
        require_ssd
        if is_running; then echo "$SERIAL is already running."; exit 0; fi
        extra=(-no-snapshot-save -no-boot-anim)
        if [ "${2:-}" = "--headless" ]; then extra+=(-no-window -no-audio); fi
        nohup "$EMULATOR" -avd "$AVD" "${extra[@]}" \
            > "$HOME/Library/Caches/DeskMelt/android-emulator.log" 2>&1 &
        echo "Started $AVD (log: ~/Library/Caches/DeskMelt/android-emulator.log). Waiting for the boot…"
        "$ADB" wait-for-device
        for _ in $(seq 1 180); do
            if [ "$("$ADB" -s "$SERIAL" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = "1" ]; then
                echo "$SERIAL has booted."
                exit 0
            fi
            sleep 2
        done
        echo "The emulator did not finish booting in 6 minutes; see the log." >&2
        exit 1
        ;;
    stop)
        if is_running; then "$ADB" -s "$SERIAL" emu kill; else echo "No emulator is running."; fi
        ;;
    status)
        ensure_ssd_link
        if [ -d "$SSD_LINK/avd" ]; then echo "SSD: $(readlink "$SSD_LINK")"; else echo "SSD: not connected"; fi
        "$ADB" devices -l
        ;;
    install)
        require_ssd
        is_running || { echo "Start the emulator first: scripts/android-emulator.sh start" >&2; exit 1; }
        ANDROID_SERIAL="$SERIAL" exec scripts/build-android.sh debug --install
        ;;
    *)
        sed -n '2,15p' "$0" >&2
        exit 2
        ;;
esac
