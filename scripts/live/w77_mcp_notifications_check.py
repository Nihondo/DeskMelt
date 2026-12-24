#!/usr/bin/env python3
"""W-77 (3): the MCP helper's `notifications` does not wait for the app icons (no `wait_for_notification_icons`).

  python3 -I scripts/live/w77_mcp_notifications_check.py [--server mac-server]

Opens a Terminal window of its own on the Mac server (cmd+n in an existing Terminal window, or launches Terminal), posts a
notification with `osascript display notification` from it, and polls the helper's `notifications` until it is listed. Every
call is timed: a call that waited for icons (up to 0.7 s) would show; none may take longer than --max-call seconds. The
window it made is closed afterwards (the existing windows are never touched).
Evidence: docs/tests/w77-mcp-notifications-<server>-<date>/.
"""
import argparse
import datetime
import pathlib
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
from testlib import Ledger, McpClient, Run
from testlib.lab import device_name  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", type=device_name, default=device_name("mac-server"))
    ap.add_argument("--max-call", type=float, default=0.5, help="the longest a `notifications` call may take, seconds")
    args = ap.parse_args()
    with Run(f"w77-mcp-notifications-{args.server}", date=datetime.date.today().strftime("%Y%m%d")) as t, \
            Ledger(log=t.log) as owned, McpClient.installed() as mcp:
        mine = None
        marker = f"W77-PROBE-{datetime.datetime.now():%H%M%S}"
        windows = mcp.call("windows", server=args.server, app="Terminal").require_ok().data["windows"]
        before = {w["windowID"] for w in windows}
        t.note("Terminal windows before", str(sorted(before)))
        if windows:
            mcp.call("key", server=args.server, window_id=windows[0]["windowID"], chord="cmd+n").require_ok()
        else:
            mcp.call("launch_app", server=args.server, app="Terminal").require_ok()
        for _ in range(20):
            time.sleep(0.5)
            now = mcp.call("windows", server=args.server, app="Terminal").require_ok().data["windows"]
            new = [w for w in now if w["windowID"] not in before]
            if new:
                mine = new[0]["windowID"]
                break
        t.check("made a Terminal window of its own", mine is not None)
        if mine is None:
            return
        owned.add(f"close Terminal window {mine}", lambda: mcp.call("close_window", server=args.server, window_id=mine))
        time.sleep(1.0)
        mcp.call("type", server=args.server, window_id=mine,
                 text=f"osascript -e 'display notification \"{marker} body\" with title \"{marker}\"'").require_ok()
        mcp.call("key", server=args.server, window_id=mine, chord="enter").require_ok()
        posted = time.monotonic()
        durations, found_at = [], None
        for _ in range(60):
            started = time.monotonic()
            data = mcp.call("notifications", server=args.server).require_ok().data
            durations.append(time.monotonic() - started)
            items = data.get("notifications", data) if isinstance(data, dict) else data
            if any(marker in str(item) for item in (items or [])):
                found_at = time.monotonic() - posted
                break
            time.sleep(0.5)
        t.note("call durations (s)", ", ".join(f"{d:.2f}" for d in durations))
        t.check("the notification was listed", found_at is not None)
        t.check(f"no `notifications` call took longer than {args.max_call} s (max {max(durations):.2f} s)", max(durations) <= args.max_call)
        if found_at is not None:
            t.note("seconds from posting to being listed", f"{found_at:.1f}")


if __name__ == "__main__":
    main()
