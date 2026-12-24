#!/usr/bin/env python3
"""Drive the test keyboard (GL.iNet Comet Q) by hand: scripts/hidkbd.py <command>.

  status                          the Comet's HID state (no key is sent)
  fingerprint HOST [PORT]         the certificate's SHA-256, to put into DESKMELT_COMET_FINGERPRINT
  tap KEY [KEY...]                press and release each key        (needs --target)
  chord A+B+C                     modifiers down, key, release      (needs --target)
  hold KEY MS                     press, wait, release              (needs --target)
  release-all                     release everything and reset the device's HID

Key names are PiKVM web names (KeyA, ControlLeft, Backquote, KanaMode ...) or aliases (hankaku, henkan,
cmd, ctrl, ...). `--target` (windows-pc, windows-vm, android-tablet, local-mac, ipad) is checked before anything is sent;
`--confirm-target ipad` is required for the iPad, which cannot be checked from here.
Setup: see scripts/testlib/hidkbd.py (DESKMELT_COMET_HOST / _FINGERPRINT / _USER, Keychain password).
"""
import argparse
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from testlib.hidkbd import CometError, CometKeyboard, TargetMismatch, UnsupportedKey, certificate_fingerprint  # noqa: E402


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("command", choices=["status", "fingerprint", "tap", "chord", "hold", "release-all"])
    ap.add_argument("args", nargs="*")
    ap.add_argument("--target")
    ap.add_argument("--confirm-target", dest="confirm")
    ap.add_argument("--hold-ms", type=int, default=60)
    a = ap.parse_args(argv)
    try:
        if a.command == "fingerprint":
            if not a.args:
                ap.error("fingerprint needs HOST")
            print(certificate_fingerprint(a.args[0], int(a.args[1]) if len(a.args) > 1 else 443))
            return 0
        with CometKeyboard.from_env() as kb:
            if a.command == "status":
                print(kb.status())
                return 0
            if a.command == "release-all":
                errors = kb.release_all(quiet=True)
                print("released" if not errors else "released with errors: " + "; ".join(errors))
                return 1 if errors else 0
            if not a.target:
                ap.error(f"{a.command} needs --target (the machine the Comet is plugged into)")
            kb.expect_target(a.target, confirm=a.confirm == a.target)
            if a.command == "tap":
                for k in a.args:
                    kb.tap(k, hold_ms=a.hold_ms)
            elif a.command == "chord":
                kb.chord(a.args[0], hold_ms=max(a.hold_ms, 80))
            elif a.command == "hold":
                kb.hold(a.args[0], int(a.args[1]))
            print(f"sent to {a.target}: {a.command} {' '.join(a.args)}")
            return 0
    except (UnsupportedKey, TargetMismatch) as e:
        print(f"refused (nothing sent): {e}", file=sys.stderr)
        return 2
    except CometError as e:
        print(f"error: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
