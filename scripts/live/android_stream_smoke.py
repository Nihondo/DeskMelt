#!/usr/bin/env python3
"""Android stream smoke (TEST-EXPANSION Phase 4a): the Android client on a real device connects to a real server, opens a window
and its decoder keeps rendering the pictures.

  python3 -I scripts/live/android_stream_smoke.py --device android-tablet --server mac-vm
  python3 -I scripts/live/android_stream_smoke.py --device android-handheld --server windows-pc
  python3 -I scripts/live/android_stream_smoke.py --serial 192.0.2.10:40000 --server mac-vm --label "Mac VM"

The window is a Key Probe this check starts on the server (testlib.keyprobe; stopped and removed at the end). The app is restarted
(force-stop, then `--es welcome off`), the server is tapped in its list by the name it was saved under (`--label`, by default the
server's configured name) and the Key Probe by its title, as a person would: no debug entry opens the window (the decision of
TEST-EXPANSION §10.4). While the stage shows it, a protocol client (RawClient, a stream of its own on the same window) types a letter
every half second, so the picture keeps changing. What is judged comes from the app's one-line states (`logcat -s DeskMelt:I`,
ClientViewModel.log): connected throughout, a stream and a decoder, frames and rendered pictures growing, no decoder reset or error
(testlib.android.judge_stream; the counters are the connection's, so the stream's are differences). Leaving: Back closes the stage.

Not run (exit code 2, UNMET, not FAIL): the device is not on adb, the app is not in front after the start (locked screen), or the
device could not resolve the server's name (its Tailscale is off: `failed to lookup address information`).
Evidence: docs/tests/android-stream-smoke-<device>-<server>-<date>/ (RESULT.json, run.log, app-log.txt, list.png, stage.png)."""
import argparse
import pathlib
import re
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[0]))
from testlib import Ledger, RawClient, Run  # noqa: E402
from testlib.android import Android, judge_stream, lookup_failed, parse_status  # noqa: E402
from testlib.keyprobe import SERVERS, probe_for  # noqa: E402
from testlib.lab import device_name, device_role, device_value  # noqa: E402
from testlib.rawclient import KEY_A, KEY_B, KEY_C, KEY_V, KEY_Z  # noqa: E402

LETTERS = [KEY_A, KEY_B, KEY_C, KEY_V, KEY_Z]


def states(lines):
    return [s for s in map(parse_status, lines) if s]


def wait_lines(device, predicate, timeout):
    """The app's lines once `predicate(lines)` holds, or None after `timeout` (the lines are re-read each time)."""
    end = time.monotonic() + timeout
    while True:
        lines = device.status_lines()
        if predicate(lines):
            return lines
        if time.monotonic() > end:
            return None
        time.sleep(0.7)


def connected(lines):
    return any((s := parse_status(line)) and s["state"] == "connected" and s.get("server") for line in lines)


def smoke(t, owned, device, args, raw_host, label):
    t.phase("the device")
    if not device.is_connected():
        return t.unmet(f"{device.serial} is not on adb (connect it: USB, or `adb connect` for wireless debugging)")
    t.note("device model", device.model())

    t.phase("the test window")
    probe = probe_for(args.server, f"asm{time.strftime('%H%M%S')}", ledger=owned, log=t.log)
    probe.start()
    t.check("the Key Probe window is up", True, probe.title)
    raw = RawClient(raw_host, name="android-stream-smoke")
    owned.add("protocol connection", raw.close)
    opened = raw.open_window(probe.title, timeout=30)
    if not t.check("the server lists the window", opened is not None, probe.title):
        return
    typing_stream, _ = opened

    t.phase("the app connects")
    device.restart_app()
    if not device.app_in_front():
        return t.unmet(f"the app is not in front after the start (locked?): {device.focused_window()[:120]}")
    device.mark_log()
    t.artifact(device.screenshot(t.dir / "list.png"), "the server list")
    server = device.wait_for(rf"^{re.escape(label)}$", timeout=10)
    if not t.check("the server is in the app's list", server is not None, label):
        return
    device.tap(server)
    lines = wait_lines(device, lambda ls: connected(ls) or lookup_failed(ls), timeout=25)
    if lines and lookup_failed(lines) and not connected(lines):
        return t.unmet("the device could not resolve the server's name: its Tailscale is off")
    if not t.check("the app connects", lines is not None and connected(lines),
                   (states(lines or device.status_lines()) or [{}])[-1].get("state")):
        return

    t.phase("the window opens and pictures come")
    card = device.find_scrolling(re.escape(probe.title))
    if not t.check("the window is in the app's list", card is not None, probe.title):
        t.artifact(device.screenshot(t.dir / "no-window.png"), "the list without the window")
        return
    before_lines = device.status_lines()
    before = (states(before_lines) or [None])[-1]
    device.tap(card)
    owned.add("leave the stage", device.back)
    first = wait_lines(device, lambda ls: any((s.get("rendered") or 0) > ((before or {}).get("rendered") or 0)
                                              for s in states(ls[len(before_lines):])), timeout=20)
    t.check("a first picture is rendered", first is not None)
    for i in range(int(args.seconds * 2)):
        raw.tap(typing_stream, LETTERS[i % len(LETTERS)])
        time.sleep(0.5)
    time.sleep(1.0)
    t.artifact(device.screenshot(t.dir / "stage.png"), "the stage with the Key Probe")
    lines = device.status_lines()
    (t.dir / "app-log.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
    t.artifact(t.dir / "app-log.txt", "the app's lines")
    during = states(lines[len(before_lines):])
    if during:
        last = during[-1]
        t.note("stream", {key: last.get(key) for key in ("server", "stream", "frames", "key", "keyReq", "decoder", "rendered", "resets")})
    for name, ok, detail in judge_stream(before, during, min_rendered=args.min_rendered):
        t.check(name, ok, detail)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--device", help="a configured Android device (android-tablet, android-handheld or its name)")
    ap.add_argument("--serial", help="the adb serial, for a device that is not configured (or another transport of one)")
    ap.add_argument("--server", required=True, type=device_name, help=f"a configured server ({', '.join(sorted(SERVERS))})")
    ap.add_argument("--label", help="the server's name in the app's list (default: the server's configured name)")
    ap.add_argument("--seconds", type=float, default=8.0, help="how long the window is typed into while shown (default 8)")
    ap.add_argument("--min-rendered", type=int, default=5, help="rendered pictures the stream must reach (default 5)")
    args = ap.parse_args()
    serial = args.serial or (args.device and device_value(device_role(args.device), "adb_serial"))
    if not serial:
        ap.error("give --device (configured with an adb_serial) or --serial")
    if args.server not in SERVERS or not SERVERS[args.server][2]:
        ap.error(f"{args.server} is not a configured server with an address and SSH host")
    name = device_name(device_role(args.device)) if args.device else re.sub(r"[^A-Za-z0-9]+", "-", serial)
    with Run(f"android-stream-smoke-{name}-{args.server}") as t, Ledger(log=t.log) as owned:
        smoke(t, owned, Android(serial, log=t.log), args, SERVERS[args.server][2], args.label or args.server)
    return t.finish()


if __name__ == "__main__":
    sys.exit(main())
