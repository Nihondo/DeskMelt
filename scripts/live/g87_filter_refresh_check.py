#!/usr/bin/env python3
"""G-87: a Mac server's window stream keeps showing the window after it was off screen (dbb8a54, `onScreenWindowsOnly: true`).

`WindowCaptureSession.refreshFilter()` now lists only on-screen windows and defers the filter while the window or its app is
off screen (minimized, hidden), retrying when it is back (`refreshFilterIfPending`). A wrong deferral leaves the stream blank
(empty filter) or frozen on return. This check makes its own TextEdit document and keeps ONE stream open on it (client A):

  1. minimize with cmd+m, then a second client (B) opens the minimized window, which restores it (SetWindowMinimized false);
  2. hide TextEdit with cmd+h, then unhide it with `open -a TextEdit` over ssh;
  3. cmd+s: the Save sheet (another process, openAndSavePanelService) shows in A's picture; Escape;
  4. the entire-screen stream shows the typing.

After 1 and 2 text typed into the document must show in A's picture: the change against the earlier picture is small but not
zero (a blank stream changes nearly everything, a frozen one nothing), and A's stream ID is the one it had (not reopened).
The server's log must have no `no sample within` for the run. The document is closed without saving.

  python3 -I scripts/live/g87_filter_refresh_check.py --server <name> --ssh <ssh host>

Not in run_all: it minimizes and hides windows, so only on a Mac nobody is working on. Evidence:
docs/tests/g87-filter-refresh-<server>-<date>/.
"""
import argparse
import datetime
import json
import pathlib
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[0]))
sys.path.insert(0, str(HERE))
from testlib import Ledger, McpClient, Run, ssh, wait_until  # noqa: E402
from testlib.lab import device_name  # noqa: E402
import close_textedit_doc  # noqa: E402

DISPLAY_ID = 4294967295


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", type=device_name, required=True)
    ap.add_argument("--ssh", required=True, help="ssh destination of the same Mac (unhide with open -a, server PID)")
    args = ap.parse_args()
    srv = args.server
    started = time.time()

    with Run(f"g87-filter-refresh-{srv}", date=datetime.date.today().strftime("%Y%m%d")) as t, \
            McpClient.installed(timeout=60) as mcp, Ledger(log=t.log) as owned:

        def windows(client=mcp):
            return client.call("windows", server=srv, app="TextEdit").require_ok().data["windows"]

        def window(wid):
            return next((w for w in windows() if w["windowID"] == wid), None)

        def text_of(wid):
            nodes = mcp.call("snapshot", server=srv, window_id=wid, format="json", max_nodes=250).require_ok().data["nodes"]
            return next((n.get("value") for n in nodes if n.get("role") == "textArea"), "") or ""

        def stream_ids():
            data = mcp.call("stats", server=srv, window_id=wid).require_ok().data
            return sorted({s.get("streamID") or s.get("streamId") or s.get("stream_id") for s in data.get("streams", [])} - {None})

        def shot(name):
            mcp.call("wait", server=srv, window_id=wid, stable_ms=700, stable_ratio=0.002, timeout_ms=10000)
            r = mcp.call("screenshot", server=srv, window_id=wid).require_ok()
            t.artifact(r.save_images(t.dir, name)[0])
            return r.data["shotId"]

        def diff(a, b):
            return mcp.call("compare", shot_a=a, shot_b=b, threshold=8).require_ok().data["diff"]

        def typed_shows(label, before_shot, marker):
            mcp.call("type", server=srv, window_id=wid, text=marker).require_ok()
            landed = wait_until(lambda: marker in text_of(wid), 8, what=f"{marker!r} in the document")
            t.check(f"{label}: the typing reached the document", bool(landed))
            after = shot(label.replace(" ", "-"))
            d = diff(before_shot, after)
            t.note(f"{label}_diff", d)
            t.check(f"{label}: A's picture shows the new text (0 < changed < 0.3)", 0 < d["changedRatio"] < 0.3,
                    f"changedRatio {d['changedRatio']:.4f}")
            ids = stream_ids()
            t.check(f"{label}: A's stream is the one it opened", ids == first_ids, f"{ids} vs {first_ids}")
            return after

        t.phase("server process")
        pid_before = ssh(args.ssh, "pgrep -x DeskMeltServer || true", log=t.log).split()
        t.note("server_pid", pid_before)

        t.phase("a TextEdit document of this run")
        existing = windows()
        launched = []
        if not existing:
            ssh(args.ssh, "open -a TextEdit", log=t.log)   # the server's launch_app refused TextEdit on the test Mac (2026-12-10)
            launched = existing = wait_until(windows, 15, what="a TextEdit window after launching it")
        ids_before = {w["windowID"] for w in existing}
        mcp.call("key", server=srv, window_id=existing[0]["windowID"], chord="cmd+n").require_ok()
        doc = wait_until(lambda: [w for w in windows() if w["windowID"] not in ids_before and w["title"] not in ("保存", "開く")],
                         10, what="new TextEdit document")[0]
        # Only the Open panel TextEdit shows at launch is dismissed: a document it restored is the user's (review of G-87).
        for w in launched:
            if w["title"] == "開く":
                mcp.call("key", server=srv, window_id=w["windowID"], chord="escape")
            else:
                t.note("left open", f"{w['windowID']} (restored at launch)")
        wid = doc["windowID"]
        t.note("document", f"{wid} ({doc['title']})")

        def close_doc():
            if not close_textedit_doc.close_document(mcp, srv, wid):
                raise RuntimeError(f"TextEdit document {wid} is still open")

        owned.add(f"TextEdit document {wid}", close_doc)

        mcp.call("type", server=srv, window_id=wid, text="G87 base ").require_ok()
        base = shot("base")
        first_ids = stream_ids()
        t.note("stream_ids", first_ids)
        t.check("A has one stream on the document", len(first_ids) == 1, f"{first_ids}")

        t.phase("minimize, restore from another client")
        mcp.call("key", server=srv, window_id=wid, chord="cmd+m").require_ok()
        wait_until(lambda: (window(wid) or {}).get("isMinimized") is True, 8, what="document minimized")
        time.sleep(1.5)
        with McpClient.installed(timeout=60) as other:
            other.call("screenshot", server=srv, window_id=wid, return_image=False).require_ok()
            restored = wait_until(lambda: window(wid) is not None and not window(wid).get("isMinimized"), 10, what="document restored")
            t.check("B restored the minimized document", bool(restored))
        after_restore = typed_shows("after restore", base, "restored ")

        t.phase("hide, unhide")
        def display_shot():
            mcp.call("wait", server=srv, window_id=DISPLAY_ID, stable_ms=700, stable_ratio=0.002, timeout_ms=10000)
            return mcp.call("screenshot", server=srv, window_id=DISPLAY_ID, max_dimension=1280, return_image=False).require_ok().data["shotId"]
        shown = display_shot()
        mcp.call("key", server=srv, window_id=wid, chord="cmd+h").require_ok()
        time.sleep(1.5)
        # lsappinfo over ssh reads NULL (another session): the hiding is judged from the entire screen instead.
        dh = mcp.call("compare", shot_a=shown, shot_b=display_shot(), threshold=8).require_ok().data["diff"]
        t.note("hide_display_diff", dh)
        t.check("cmd+h took the document off the screen (entire screen changed > 0.02)", dh["changedRatio"] > 0.02,
                f"changedRatio {dh['changedRatio']:.4f}")
        ssh(args.ssh, "open -a TextEdit", log=t.log)
        time.sleep(1.0)
        after_unhide = typed_shows("after unhide", after_restore, "unhidden ")

        t.phase("Save sheet")
        sheet_ids = {w["windowID"] for w in windows()}
        mcp.call("key", server=srv, window_id=wid, chord="cmd+s").require_ok()
        sheet = wait_until(lambda: [w for w in windows() if w["windowID"] not in sheet_ids and w["title"] == "保存"], 10,
                           what="the Save sheet")
        t.check("the Save sheet opened", bool(sheet))
        with_sheet = shot("save-sheet")
        d = diff(after_unhide, with_sheet)
        t.note("sheet_diff", d)
        t.check("A's picture shows the sheet (changed > 0.05)", d["changedRatio"] > 0.05, f"changedRatio {d['changedRatio']:.4f}")
        mcp.call("key", server=srv, window_id=wid, chord="escape").require_ok()
        gone = wait_until(lambda: not [w for w in windows() if w["title"] == "保存" and w["windowID"] not in sheet_ids], 8,
                          what="the Save sheet gone")
        t.check("the Save sheet closed", bool(gone))

        t.phase("entire screen")
        d1 = mcp.call("screenshot", server=srv, window_id=DISPLAY_ID, max_dimension=1280, return_image=False).require_ok().data["shotId"]
        mcp.call("type", server=srv, window_id=wid, text="display ").require_ok()
        mcp.call("wait", server=srv, window_id=DISPLAY_ID, stable_ms=700, stable_ratio=0.002, timeout_ms=10000)
        d2r = mcp.call("screenshot", server=srv, window_id=DISPLAY_ID, max_dimension=1280).require_ok()
        t.artifact(d2r.save_images(t.dir, "display")[0])
        dd = mcp.call("compare", shot_a=d1, shot_b=d2r.data["shotId"], threshold=8).require_ok().data["diff"]
        t.note("display_diff", dd)
        t.check("the entire-screen picture shows the typing (0 < changed < 0.3)", 0 < dd["changedRatio"] < 0.3,
                f"changedRatio {dd['changedRatio']:.4f}")

        t.phase("server log and process")
        since = time.time() - started + 5
        logs = mcp.call("server_logs", server=srv, since_seconds=since, contains="no sample within").require_ok().data
        lines = logs.get("lines") or []
        t.note("no_sample_lines", lines)
        t.check("no stream ended for want of samples", not lines, f"{len(lines)} lines")
        acts = mcp.call("server_logs", server=srv, since_seconds=since, contains="activity").require_ok().data
        t.note("activity_lines", acts.get("lines"))
        (t.dir / "activity.json").write_text(json.dumps(acts, ensure_ascii=False, indent=1))
        pid_after = ssh(args.ssh, "pgrep -x DeskMeltServer || true", log=t.log).split()
        t.check("the server process is the same", pid_after == pid_before, f"{pid_before} -> {pid_after}")
    sys.exit(1 if t.failed or owned.errors else 0)


if __name__ == "__main__":
    main()
