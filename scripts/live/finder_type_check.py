#!/usr/bin/env python3
"""Typing check on macOS: type text into the search field of a NEW Finder window and read it back.

Sends `key cmd+n` (new Finder window this script owns), `key cmd+f`, a `click` on the search field,
`type`, then reads the field's value from the accessibility tree, and finally `key escape` to leave the search. Verifies that the
window title changes once the search runs, the typed text (ASCII and Japanese) is in the field, Escape
ends the search, and the user's own Finder windows are untouched. Closes the window it created.

  python3 -I scripts/live/finder_type_check.py --server mac-vm
  python3 -I scripts/live/finder_type_check.py --server mac-vm --text "dm-type-test"

Do not run it against a Mac somebody is working on: `type` activates the target window. Evidence:
docs/tests/mcp-finder-type-<server>-<date>/.
"""
import argparse
import datetime
import pathlib
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
from testlib import Ledger, McpClient, McpError, Run, wait_until  # noqa: E402
from testlib.lab import device_name  # noqa: E402


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", type=device_name, required=True)
    ap.add_argument("--text", default="dm-type-テスト", help="text to type (default mixes ASCII and Japanese)")
    ap.add_argument("--config")
    ap.add_argument("--binary")
    args = ap.parse_args()
    client = (McpClient([args.binary] + (["--config", args.config] if args.config else []), timeout=60)
              if args.binary else McpClient.installed(config=args.config, timeout=60))
    srv = args.server

    def windows(mcp):
        return mcp.call("windows", server=srv).require_ok().data["windows"]

    def title(mcp, wid):
        return next((w["title"] for w in windows(mcp) if w["windowID"] == wid), None)

    def field_values(mcp, wid):
        nodes = mcp.call("snapshot", server=srv, window_id=wid, format="json", max_nodes=250).require_ok().data["nodes"]
        return [n.get("value") for n in nodes if n.get("role") in ("textField", "searchField")]

    with Run(f"mcp-finder-type-{srv}", date=datetime.date.today().strftime("%Y%m%d")) as t, \
            client as mcp, Ledger(log=t.log) as owned:
        t.phase("new Finder window")
        before = windows(mcp)
        finder = [w for w in before if w.get("bundleID") == "com.apple.finder" and w.get("windowID") != 4294967295]
        t.check("a Finder window exists to receive cmd+n", bool(finder))
        if not finder:
            return
        originals = {w["windowID"]: w["title"] for w in finder}
        ids_before = {w["windowID"] for w in before}
        mcp.call("key", server=srv, window_id=finder[0]["windowID"], chord="cmd+n").require_ok()
        wid = wait_until(lambda: [w for w in windows(mcp) if w["windowID"] not in ids_before
                                  and w.get("bundleID") == "com.apple.finder"], 10, what="new Finder window")[0]["windowID"]
        owned.add(f"window {wid}", lambda: (mcp.call("close_window", server=srv, window_id=wid),
                                            mcp.call("wait", server=srv, window_id=wid, window_gone=True, timeout_ms=8000)))
        mcp.call("wait", server=srv, window_id=wid, stable_ms=600, stable_ratio=0.002, timeout_ms=10000)
        start_title = title(mcp, wid)
        t.note("window_id", wid)
        t.note("start_title", start_title)

        t.phase("search and type")
        # the window must be in front and ready before the keys count
        wait_until(lambda: mcp.call("windows", server=srv).require_ok().data.get("frontWindowID") == wid, 6, what="window in front")
        # Do NOT send cmd+a before typing: measured on mac-vm (2026-11-16) it made `type` fail 4/4 times, without it 4/4
        # worked. Read the field back and retry the whole step up to 3 times.
        values, r = [], {}
        for attempt in range(1, 4):
            mcp.call("key", server=srv, window_id=wid, chord="cmd+f").require_ok()
            try:  # wait for the field itself, then click it: cmd+f alone left the keyboard focus elsewhere now and then
                wait_until(lambda: field_values(mcp, wid), 4, what="search field")
                mcp.call("click", server=srv, window_id=wid, selector={"role": "textField"}).require_ok()
            except (TimeoutError, McpError) as e:
                t.log(f"attempt {attempt}: no clickable search field ({e})")
            time.sleep(0.4)
            r = mcp.call("type", server=srv, window_id=wid, text=args.text).require_ok().data
            time.sleep(0.8)
            values = field_values(mcp, wid)
            if args.text in values:
                break
            t.log(f"attempt {attempt}: field values {values}")
        t.note("type_attempts", attempt)
        t.check("type reports every character", r.get("typedChars") == len(args.text), f"{r.get('typedChars')} of {len(args.text)}")
        # Finder's title shows the search scope only once a query is being searched
        searching = None
        try:
            searching = wait_until(lambda: title(mcp, wid) != start_title and title(mcp, wid), 6, what="title change")
        except TimeoutError:
            pass
        t.check("title changes while searching", bool(searching) and searching != start_title, f"{start_title!r} -> {searching!r}")
        t.note("field_values", values)
        t.check("the typed text is in the search field", args.text in values, f"{values}")
        t.artifact(mcp.call("screenshot", server=srv, window_id=wid).require_ok().save_images(t.dir, "typed")[0])

        t.phase("escape")
        mcp.call("key", server=srv, window_id=wid, chord="escape").require_ok()
        back = wait_until(lambda: title(mcp, wid) == start_title and start_title, 6, what="title back")
        t.check("Escape ends the search", back == start_title, f"{title(mcp, wid)!r}")
        t.check("the search field is gone", args.text not in field_values(mcp, wid))

        t.phase("the user's windows are untouched")
        now = {w["windowID"]: w["title"] for w in windows(mcp)}
        t.check("original Finder windows keep their titles", all(now.get(i) == v for i, v in originals.items()),
                f"{originals} -> { {i: now.get(i) for i in originals} }")
    sys.exit(1 if t.failed or owned.errors else 0)


if __name__ == "__main__":
    main()
