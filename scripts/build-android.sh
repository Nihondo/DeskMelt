#!/bin/bash
# Builds the Android client (A-01): the Rust bridge `dm-android` for arm64-v8a with cargo-ndk, the UniFFI Kotlin
# bindings, then the APK with Gradle. Build output stays outside Dropbox (~/Library/Caches/DeskMelt/android).
#
#   scripts/build-android.sh [debug|release] [--install] [--tests] [--sign]
#     --install  use local deploy-android.sh when available (debug), otherwise adb install -r (ANDROID_SERIAL selects a device)
#     --tests    also run the Gradle JVM unit tests
#     --sign     align and sign the release APK using DESKMELT_ANDROID_KEYSTORE (or scripts/release_credentials.sh)
#   Set DESKMELT_ANDROID_DIST to copy the final APK into that directory.
#
# Needs (see docs/plan/android-client-plan.md, Phase 0): Homebrew openjdk@21 and gradle, android-commandlinetools with
# platform-tools, platforms;android-37.0, build-tools;36.1.0 and ndk;29.0.14206865, the rustup targets
# aarch64-linux-android / x86_64-linux-android, and `cargo install cargo-ndk`.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PROFILE=debug
INSTALL=0
TESTS=0
SIGN=0
for argument in "$@"; do
    case "$argument" in
        debug|release) PROFILE="$argument" ;;
        --install) INSTALL=1 ;;
        --tests) TESTS=1 ;;
        --sign) SIGN=1 ;;
        *) echo "unknown argument: $argument" >&2; exit 2 ;;
    esac
done

if [ "$SIGN" = 1 ] && [ "$PROFILE" != release ]; then
    echo "--sign can only be used with release builds." >&2
    exit 2
fi

if [ "$INSTALL" = 1 ] && [ "$PROFILE" = debug ] && [ -f "$ROOT/scripts/deploy-android.sh" ]; then
    DEPLOY_ARGUMENTS=()
    [ "$TESTS" = 1 ] && DEPLOY_ARGUMENTS+=(--tests)
    exec bash "$ROOT/scripts/deploy-android.sh" ${DEPLOY_ARGUMENTS[@]+"${DEPLOY_ARGUMENTS[@]}"}
fi
if [ "$INSTALL" = 1 ] && [ "$PROFILE" = release ] && [ "$SIGN" != 1 ]; then
    echo "Release APKs are unsigned; pass --sign or use debug --install." >&2
    exit 2
fi

export JAVA_HOME="${JAVA_HOME:-/opt/homebrew/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home}"
export ANDROID_HOME="${ANDROID_HOME:-/opt/homebrew/share/android-commandlinetools}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$ANDROID_HOME/ndk/29.0.14206865}"
# Homebrew's keg-only rustup first: Homebrew's own rustc has no Android standard library (as for Windows, E0463).
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$ANDROID_HOME/platform-tools:$PATH"
CACHE="$HOME/Library/Caches/DeskMelt/android"
export CARGO_TARGET_DIR="$CACHE/cargo"

APP="$ROOT/Apps/DeskMeltAndroid/app"
RUST="$ROOT/Apps/DeskMeltRust"
CARGO_PROFILE_FLAG=()
[ "$PROFILE" = release ] && CARGO_PROFILE_FLAG=(--release)

echo "== Rust bridge (arm64-v8a, $PROFILE)"
mkdir -p "$APP/src/main/jniLibs" "$APP/src/main/generated"
(cd "$RUST" && python3 "$ROOT/scripts/build-paths.py" rust -- cargo ndk -t arm64-v8a --platform 33 \
    -o "$APP/src/main/jniLibs" build -p dm-android ${CARGO_PROFILE_FLAG[@]+"${CARGO_PROFILE_FLAG[@]}"})
if [ "$PROFILE" = release ]; then
    LLVM_STRIP=""
    for candidate in "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin/llvm-strip; do
        if [ -x "$candidate" ]; then
            LLVM_STRIP="$candidate"
            break
        fi
    done
    [ -n "$LLVM_STRIP" ] || { echo "llvm-strip not found under $ANDROID_NDK_HOME" >&2; exit 1; }
    "$LLVM_STRIP" --strip-unneeded "$APP/src/main/jniLibs/arm64-v8a/libdm_android.so"
fi

echo "== Kotlin bindings"
LIBRARY="$CARGO_TARGET_DIR/aarch64-linux-android/$PROFILE/libdm_android.so"
(cd "$RUST" && CARGO_TARGET_DIR="$CACHE/cargo-host" cargo run -q --features bindgen --bin uniffi-bindgen -- \
    generate --library "$LIBRARY" --language kotlin --no-format --out-dir "$APP/src/main/generated")

echo "== Gradle"
GRADLE_TASK=assembleDebug
[ "$PROFILE" = release ] && GRADLE_TASK=assembleRelease
GRADLE_TASKS=("$GRADLE_TASK")
[ "$TESTS" = 1 ] && GRADLE_TASKS+=(testDebugUnitTest)
(cd "$ROOT/Apps/DeskMeltAndroid" && ./gradlew --project-cache-dir "$CACHE/gradle-project" "${GRADLE_TASKS[@]}")

APK_DIR="$CACHE/gradle-build/app/outputs/apk/$PROFILE"
APK="$(python3 - "$APK_DIR" <<'PY'
import json
from pathlib import Path
import sys

directory = Path(sys.argv[1])
entries = json.loads((directory / "output-metadata.json").read_text())["elements"]
if len(entries) != 1:
    sys.exit("Expected a single Android APK")
print(directory / entries[0]["outputFile"])
PY
)"
if [ "$SIGN" = 1 ]; then
    CREDENTIALS="${DESKMELT_RELEASE_CONFIG:-$ROOT/scripts/release_credentials.sh}"
    if [ -z "${DESKMELT_ANDROID_KEYSTORE:-}" ] && [ -f "$CREDENTIALS" ]; then
        # shellcheck source=/dev/null
        source "$CREDENTIALS"
    fi
    KEYSTORE="${DESKMELT_ANDROID_KEYSTORE:?set DESKMELT_ANDROID_KEYSTORE or configure scripts/release_credentials.sh}"
    KEY_ALIAS="${DESKMELT_ANDROID_KEY_ALIAS:?set DESKMELT_ANDROID_KEY_ALIAS or configure scripts/release_credentials.sh}"
    [ -f "$KEYSTORE" ] || { echo "Android keystore not found: $KEYSTORE" >&2; exit 1; }
    BUILD_TOOLS="$ANDROID_HOME/build-tools/36.1.0"
    if [ ! -x "$BUILD_TOOLS/apksigner" ]; then
        BUILD_TOOLS="$(ls -1d "$ANDROID_HOME"/build-tools/* 2>/dev/null | sort -V | tail -n 1 || true)"
    fi
    [ -x "$BUILD_TOOLS/zipalign" ] && [ -x "$BUILD_TOOLS/apksigner" ] || {
        echo "zipalign/apksigner not found under $ANDROID_HOME/build-tools" >&2
        exit 1
    }
    if [ -n "${DESKMELT_ANDROID_KEYSTORE_PASS:-}" ]; then
        KS_PASS="$DESKMELT_ANDROID_KEYSTORE_PASS"
    else
        KEYCHAIN_SERVICE="${DESKMELT_ANDROID_KEYCHAIN_SERVICE:?set DESKMELT_ANDROID_KEYCHAIN_SERVICE or DESKMELT_ANDROID_KEYSTORE_PASS}"
        KS_PASS="$(security find-generic-password -w -s "$KEYCHAIN_SERVICE" -a "$KEY_ALIAS")"
    fi
    echo "== Align and sign APK"
    ALIGNED_APK="$APK_DIR/app-release-aligned.apk"
    SIGNED_APK="$APK_DIR/app-release-signed.apk"
    # -P 16 keeps the 16 KB page alignment AGP gave the uncompressed .so files (Android 15+ devices with 16 KB pages,
    # Google Play); -p would lower it to 4 KB. Needs build-tools 35 or later.
    "$BUILD_TOOLS/zipalign" -f -P 16 4 "$APK" "$ALIGNED_APK"
    DESKMELT_KS_PASS="$KS_PASS" "$BUILD_TOOLS/apksigner" sign \
        --ks "$KEYSTORE" \
        --ks-key-alias "$KEY_ALIAS" \
        --ks-pass env:DESKMELT_KS_PASS \
        --key-pass env:DESKMELT_KS_PASS \
        --out "$SIGNED_APK" \
        "$ALIGNED_APK"
    unset KS_PASS
    rm -f "$ALIGNED_APK"
    "$BUILD_TOOLS/apksigner" verify --verbose "$SIGNED_APK"
    "$BUILD_TOOLS/zipalign" -c -P 16 4 "$SIGNED_APK"
    APK="$SIGNED_APK"
fi

python3 "$ROOT/scripts/build-paths.py" check "$APK"
if [ -n "${DESKMELT_ANDROID_DIST:-}" ]; then
    mkdir -p "$DESKMELT_ANDROID_DIST"
    cp "$APK" "$DESKMELT_ANDROID_DIST/"
fi
echo "== APK: $APK"
if [ "$INSTALL" = 1 ]; then
    adb install -r "$APK"
fi
