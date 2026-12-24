#!/usr/bin/env python3
"""Hover check of the Windows close button (RECIPES.md recipe 3), on a window this script creates.

Launches a NEW window of an allowlisted app (default Explorer), takes a baseline picture, moves the
remote pointer onto the close button (its frame from `snapshot`; `closeButtonBounds` is not exposed by the helper), checks that the button region turned red,
moves the pointer into the client area and checks that the region returned to the baseline (the
"red remains after leaving" problem, G-40). Only `move` is sent; nothing is clicked. The window it
created is closed at the end (it never touches windows that existed before).

  python3 -I scripts/live/hover_close_check.py --server windows-pc

Timing matters (measured on windows-pc, 2026-11-16, desktop pixels sampled in the user session): after ONE
absolute pointer jump onto the button, Windows 11 Explorer shows the red hover only about 1.7 s later
(the same with a local SendInput, so it is not the server); a short trail of small relative moves
shows it within ~10 ms. Leaving is immediate. The script therefore polls for the change (up to
--timeout) and records the latency instead of looking after a fixed 0.4 s, which wrongly reported
"no hover" in the first attempts.

  python3 -I scripts/live/hover_close_check.py --server windows-pc --config my.json --app explorer.exe

Needs a Windows server whose host can encode video (windows-vm's VMware display cannot) and an
allowlist that permits the app. Evidence: docs/tests/mcp-hover-close-<server>-<date>/.
"""
import argparse
import datetime
import pathlib
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
from testlib import Ledger, McpClient, Run, wait_until  # noqa: E402
from testlib.lab import device_name  # noqa: E402


def size_of(value):
    if isinstance(value, dict):
        return value["width"], value["height"]
    return value[0], value[1]


def rect_of(value):
    if isinstance(value, dict):
        o, s = value.get("origin", value), value.get("size", value)
        return o["x"], o["y"], s["width"], s["height"]
    (x, y), (w, h) = value
    return x, y, w, h


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", type=device_name, required=True)
    ap.add_argument("--app", default="explorer.exe", help="launch the app whose id ends with this (default explorer.exe)")
    ap.add_argument("--config")
    ap.add_argument("--binary")
    ap.add_argument("--timeout", type=float, default=5.0, help="seconds to wait for a hover change (default 5)")
    args = ap.parse_args()
    client = (McpClient([args.binary] + (["--config", args.config] if args.config else []), timeout=60)
              if args.binary else McpClient.installed(config=args.config, timeout=60))
    srv = args.server

    def poll(mcp, wid, base, region, want_changed, step=0.4):
        """Screenshot until the region differs from `base` (or equals it again); returns (diff, seconds, shot)."""
        start = time.monotonic()
        while True:
            shot = mcp.call("screenshot", server=srv, window_id=wid, return_image=False).require_ok()
            diff = mcp.call("compare", shot_a=base.data["shotId"], shot_b=shot.data["shotId"], region=region).require_ok().data["diff"]
            elapsed = time.monotonic() - start
            if (diff["changedPixels"] > 0) == want_changed or elapsed >= args.timeout:
                return diff, elapsed, shot
            time.sleep(step)
    with Run(f"mcp-hover-close-{srv}", date=datetime.date.today().strftime("%Y%m%d")) as t, \
            client as mcp, Ledger(log=t.log) as owned:
        t.phase("launch a new window")
        apps = mcp.call("apps", server=srv).require_ok().data["apps"]
        app = next((a["bundleID"] for a in apps if a["bundleID"].lower().endswith(args.app.lower())), None)
        t.check("app offered", app is not None, args.app)
        if app is None:
            return
        before = {w["windowID"] for w in mcp.call("windows", server=srv).require_ok().data["windows"]}
        mcp.call("launch_app", server=srv, app=app, timeout=60).require_ok()
        new = wait_until(lambda: {w["windowID"] for w in mcp.call("windows", server=srv).require_ok().data["windows"]} - before,
                         timeout=15, what="new window")
        wid = sorted(new)[0]
        t.note("window_id", wid)
        owned.add(f"window {wid}", lambda: (mcp.call("close_window", server=srv, window_id=wid),
                                            mcp.call("wait", server=srv, window_id=wid, window_gone=True, timeout_ms=8000)))
        t.check("exactly one new window", len(new) == 1, str(sorted(new)))

        t.phase("baseline")
        # The pointer may still sit where an earlier run left it (over the new window's close button):
        # a baseline taken then is already red. Park it in the client area first.
        mcp.call("move", server=srv, window_id=wid, nx=0.5, ny=0.6).require_ok()
        mcp.call("wait", server=srv, window_id=wid, stable_ms=500, stable_ratio=0.002, timeout_ms=10000)
        base = mcp.call("screenshot", server=srv, window_id=wid).require_ok()
        t.artifact(base.save_images(t.dir, "base")[0])
        snap = mcp.call("snapshot", server=srv, window_id=wid, format="json", max_nodes=400,
                        filter={"role": "button", "nameRegex": "^(閉じる|Close)$"})
        buttons = [n for n in (snap.data or {}).get("nodes", []) if n.get("role") == "button"
                   and n.get("name") in ("閉じる", "Close")]
        t.check("close button found in the element tree", len(buttons) == 1, f"{len(buttons)} found")
        if len(buttons) != 1:
            return
        bx, by, bw, bh = rect_of(buttons[0]["frame"])  # window-relative points
        t.note("close_button_frame", [bx, by, bw, bh])
        ww, wh = size_of(base.data["windowSizePoints"])
        scale = base.data["imageWidth"] / ww
        region = {"x": bx * scale, "y": by * scale, "width": bw * scale, "height": bh * scale}
        nx, ny = (bx + bw / 2) / ww, (by + bh / 2) / wh
        t.note("region_px", region)

        t.phase("hover the close button")
        mcp.call("move", server=srv, window_id=wid, nx=nx, ny=ny).require_ok()
        d1, sec1, hover = poll(mcp, wid, base, region, True)
        t.artifact(mcp.call("screenshot", server=srv, window_id=wid).require_ok().save_images(t.dir, "hover")[0])
        t.note("hover_diff", d1)
        t.note("hover_latency_s", round(sec1, 1))
        t.check("button region changed on hover", d1["changedPixels"] > 0, f"{d1['changedPixels']} px after {sec1:.1f}s")
        t.check("button region got redder", d1["meanRgbB"][0] > d1["meanRgbA"][0] + 5,
                f"R {d1['meanRgbA'][0]:.1f} -> {d1['meanRgbB'][0]:.1f}")

        t.phase("leave the button")
        mcp.call("move", server=srv, window_id=wid, nx=0.5, ny=0.6).require_ok()
        d2, sec2, _ = poll(mcp, wid, base, region, False)
        t.artifact(mcp.call("screenshot", server=srv, window_id=wid).require_ok().save_images(t.dir, "away")[0])
        t.note("away_diff", d2)
        t.check("red does not remain after leaving", d2["changedPixels"] == 0 or d2["meanRgbB"][0] <= d2["meanRgbA"][0] + 5,
                f"{d2['changedPixels']} px after {sec2:.1f}s")
    sys.exit(1 if t.failed or owned.errors else 0)


if __name__ == "__main__":
    main()
