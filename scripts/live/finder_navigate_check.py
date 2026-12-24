#!/usr/bin/env python3
"""Input check on macOS: open a NEW Finder window, click a sidebar item, see the window change, go back.

Sends `key cmd+n` (to the Finder window found, which makes a new window this script owns) and two
`click`s by accessibility selector. Verifies: the new window appears, the clicked folder becomes the
window title, the picture changes, clicking the first sidebar item restores the title, and the
user's own Finder windows are untouched. The window it created is closed at the end.

  python3 -I scripts/live/finder_navigate_check.py --server mac-vm
  python3 -I scripts/live/finder_navigate_check.py --server mac-vm --folder 書類 --home 最近の項目

Needs `allow.apps` to include com.apple.finder and input to be allowed for the server. Sidebar names
default to Japanese or English (Downloads/Documents/Desktop, Recents). Evidence:
docs/tests/mcp-finder-navigate-<server>-<date>/.
"""
import argparse
import datetime
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
from testlib import Ledger, McpClient, Run, wait_until  # noqa: E402
from testlib.lab import device_name  # noqa: E402

FOLDERS = ("ダウンロード", "Downloads", "書類", "Documents", "デスクトップ", "Desktop")
HOMES = ("最近の項目", "Recents")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", type=device_name, required=True)
    ap.add_argument("--folder", help="sidebar item to open (default: first of Downloads/Documents/Desktop found)")
    ap.add_argument("--home", help="sidebar item that is the new window's starting folder (default: Recents)")
    ap.add_argument("--config")
    ap.add_argument("--binary")
    args = ap.parse_args()
    client = (McpClient([args.binary] + (["--config", args.config] if args.config else []), timeout=60)
              if args.binary else McpClient.installed(config=args.config, timeout=60))
    srv = args.server

    def windows(mcp):
        return mcp.call("windows", server=srv).require_ok().data["windows"]

    with Run(f"mcp-finder-navigate-{srv}", date=datetime.date.today().strftime("%Y%m%d")) as t, \
            client as mcp, Ledger(log=t.log) as owned:
        t.phase("new Finder window")
        before = windows(mcp)
        finder = [w for w in before if w.get("bundleID") == "com.apple.finder" and w.get("windowID") != 4294967295]
        t.check("a Finder window exists to receive cmd+n", bool(finder), f"{len(finder)}")
        if not finder:
            return
        originals = {w["windowID"]: w["title"] for w in finder}
        ids_before = {w["windowID"] for w in before}
        mcp.call("key", server=srv, window_id=finder[0]["windowID"], chord="cmd+n").require_ok()
        new = wait_until(lambda: [w for w in windows(mcp) if w["windowID"] not in ids_before
                                  and w.get("bundleID") == "com.apple.finder"], 10, what="new Finder window")
        wid = new[0]["windowID"]
        t.note("window_id", wid)
        t.note("start_title", new[0]["title"])
        owned.add(f"window {wid}", lambda: (mcp.call("close_window", server=srv, window_id=wid),
                                            mcp.call("wait", server=srv, window_id=wid, window_gone=True, timeout_ms=8000)))
        mcp.call("wait", server=srv, window_id=wid, stable_ms=600, stable_ratio=0.002, timeout_ms=10000)
        base = mcp.call("screenshot", server=srv, window_id=wid, return_image=False).require_ok()

        t.phase("click a sidebar folder")
        snap = mcp.call("snapshot", server=srv, window_id=wid, format="json", max_nodes=150,
                        filter={"role": "listItem"}).require_ok().data
        names = [n["name"] for n in snap.get("nodes", []) if n.get("role") == "listItem" and n.get("name")]
        t.note("sidebar", names)
        folder = args.folder or next((n for n in FOLDERS if n in names), None)
        home = args.home or next((n for n in HOMES if n in names), None)
        t.check("sidebar has a folder to open", folder in names, f"{folder!r} in {len(names)} items")
        t.check("sidebar has the starting item", home in names, repr(home))
        if folder not in names or home not in names:
            return
        mcp.call("click", server=srv, window_id=wid, selector={"role": "listItem", "name": folder}).require_ok()
        title = wait_until(lambda: next((w["title"] for w in windows(mcp) if w["windowID"] == wid and w["title"] == folder), None),
                           8, what=f"title {folder!r}")
        t.check("window title is the clicked folder", title == folder, title)
        mcp.call("wait", server=srv, window_id=wid, stable_ms=600, stable_ratio=0.002, timeout_ms=10000)
        moved = mcp.call("screenshot", server=srv, window_id=wid, return_image=False).require_ok()
        d = mcp.call("compare", shot_a=base.data["shotId"], shot_b=moved.data["shotId"]).require_ok().data["diff"]
        t.note("folder_diff_ratio", d["changedRatio"])
        t.check("picture changed", d["changedRatio"] > 0.01, f"changedRatio {d['changedRatio']:.3f}")
        t.artifact(mcp.call("screenshot", server=srv, window_id=wid).require_ok().save_images(t.dir, "folder")[0])

        t.phase("go back")
        mcp.call("click", server=srv, window_id=wid, selector={"role": "listItem", "name": home}).require_ok()
        back = wait_until(lambda: next((w["title"] for w in windows(mcp) if w["windowID"] == wid and w["title"] == home), None),
                          8, what=f"title {home!r}")
        t.check("title is the starting item again", back == home, back)

        t.phase("the user's windows are untouched")
        now = {w["windowID"]: w["title"] for w in windows(mcp)}
        t.check("original Finder windows keep their titles",
                all(now.get(i) == title0 for i, title0 in originals.items()), f"{originals} -> { {i: now.get(i) for i in originals} }")
    sys.exit(1 if t.failed or owned.errors else 0)


if __name__ == "__main__":
    main()
