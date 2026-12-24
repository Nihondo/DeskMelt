#!/usr/bin/env python3
"""Read-only MCP health check of one remote window (no input is sent).

Checks `servers`, `windows`, `snapshot`, `screenshot` (full, region, return_image false), `compare`
of two pictures of an unchanged window, `wait stable_ms` and `stats`. The window must be static:
a blinking caret or animation shows up as a failed stability check (raise --tolerance if intended).

  python3 -I scripts/live/window_readonly_check.py --server mac-vm --app finder
  python3 -I scripts/live/window_readonly_check.py --server windows-pc --window-id 8 --config /path/config.json

Uses the helper installed in ~/Applications/DeskMelt.app unless --binary is given. Results go to
docs/tests/mcp-readonly-window-<server>-<date>/ (RESULT.json, run.log, one PNG); the console gets one line.
Exit code 0 = pass.
"""
import argparse
import datetime
import json
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
from testlib import McpClient, Run  # noqa: E402
from testlib.lab import device_name  # noqa: E402


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", type=device_name, required=True)
    ap.add_argument("--app", default="finder", help="case-insensitive text to find in a window's JSON (default finder)")
    ap.add_argument("--window-id", type=int)
    ap.add_argument("--config", help="MCP config path (default: the user's own)")
    ap.add_argument("--binary", help="deskmelt-mcp binary (default: the installed helper)")
    ap.add_argument("--tolerance", type=float, default=0.001, help="changed-pixel ratio still counted as static")
    args = ap.parse_args()
    client = (McpClient([args.binary] + (["--config", args.config] if args.config else []))
              if args.binary else McpClient.installed(config=args.config))
    name = f"mcp-readonly-window-{args.server}"
    with Run(name, date=datetime.date.today().strftime("%Y%m%d")) as t, client as mcp:
        t.phase("target")
        servers = mcp.call("servers").require_ok().data["servers"]
        t.check("server configured", args.server in [s.get("name") for s in servers])
        wins = mcp.call("windows", server=args.server).require_ok().data.get("windows", [])
        t.log(json.dumps(wins, ensure_ascii=False)[:3000])
        if args.window_id is not None:
            wid = args.window_id
            t.check("window listed", any(w.get("windowID") == wid for w in wins), f"{len(wins)} windows")
        else:
            hit = [w for w in wins if args.app.lower() in json.dumps(w, ensure_ascii=False).lower()]
            t.check(f"a window matching {args.app!r} is listed", bool(hit), f"{len(wins)} windows")
            if not hit:
                return
            wid = hit[0]["windowID"]
        t.note("window_id", wid)

        t.phase("snapshot")
        snap = mcp.call("snapshot", server=args.server, window_id=wid, format="json", max_nodes=60)
        t.check("snapshot ok", not snap.is_error, snap.summary(160))
        if not snap.is_error:
            t.note("snapshot_nodes", (snap.data or {}).get("nodeCount"))
            t.check("snapshot has nodes", bool((snap.data or {}).get("nodeCount")))

        t.phase("screenshots without images")
        a = mcp.call("screenshot", server=args.server, window_id=wid, return_image=False).require_ok()
        b = mcp.call("screenshot", server=args.server, window_id=wid, return_image=False).require_ok()
        t.check("no image content", not a.images and not b.images)
        t.check("sizes match", (a.data["imageWidth"], a.data["imageHeight"]) == (b.data["imageWidth"], b.data["imageHeight"]),
                f"{a.data['imageWidth']}x{a.data['imageHeight']}")
        diff = mcp.call("compare", shot_a=a.data["shotId"], shot_b=b.data["shotId"]).require_ok().data["diff"]
        t.note("changedRatio", diff["changedRatio"])
        t.check("static window: pictures equal within tolerance", diff["changedRatio"] <= args.tolerance,
                f"changedRatio {diff['changedRatio']}")

        t.phase("region and stability")
        w, h = a.data["imageWidth"], a.data["imageHeight"]
        rw, rh = w // 2, h // 2
        r = mcp.call("screenshot", server=args.server, window_id=wid, return_image=False,
                     region={"x": 0, "y": 0, "width": rw, "height": rh}).require_ok().data
        # the region is in pixels of the last picture; the result keeps the native resolution of that part
        nr = r["normRegion"]
        t.check("region is the requested half", abs(nr["width"] - rw / w) < 0.01 and abs(nr["height"] - rh / h) < 0.01,
                f"normRegion {nr['width']:.3f}x{nr['height']:.3f}, picture {r['imageWidth']}x{r['imageHeight']}")
        stable = mcp.call("wait", server=args.server, window_id=wid, stable_ms=500,
                          stable_ratio=args.tolerance, timeout_ms=8000).require_ok().data
        t.check("wait stable_ms satisfied", stable.get("wait", {}).get("satisfied") is True, str(stable)[:200])
        st = mcp.call("stats", server=args.server, window_id=wid)
        t.check("stats ok", not st.is_error, st.summary(160))

        t.phase("one picture for the record")
        pic = mcp.call("screenshot", server=args.server, window_id=wid).require_ok()
        t.artifact(pic.save_images(t.dir, "window")[0])
    sys.exit(0 if not t.failed else 1)


if __name__ == "__main__":
    main()
