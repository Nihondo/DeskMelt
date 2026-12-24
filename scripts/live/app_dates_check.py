#!/usr/bin/env python3
"""Read-only check that a server gives its apps a date (`LaunchableApp.modifiedAt`, G-46).

Starts the installed helper as a process of its own (a long-running helper keeps the build it started with and drops
fields it does not know), asks `apps` of each server and checks the dates: every app of a Mac server has one; on a
Windows server every app with an executable path as ID has one (packaged apps have none by design).

  python3 -I scripts/live/app_dates_check.py [--server mac-server --server windows-pc] [--config PATH]

Results go to docs/tests/app-dates-<date>/ (RESULT.json, run.log); the console gets one line. Exit code 0 = pass.
"""
import argparse
import datetime
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
from testlib import McpClient, Run  # noqa: E402
from testlib.lab import device_name  # noqa: E402


def has_path_id(bundle_id):
    return "\\" in bundle_id or bundle_id.lower().endswith(".exe")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", type=device_name, action="append", help="server name (repeatable; default: all configured)")
    ap.add_argument("--config", help="MCP config path (default: the user's own)")
    args = ap.parse_args()
    with Run("app-dates", date=datetime.date.today().strftime("%Y%m%d")) as t, McpClient.installed(config=args.config) as mcp:
        configured = {s["name"]: s for s in mcp.call("servers").require_ok().data["servers"]}
        for name in args.server or list(configured):
            t.phase(name)
            result = mcp.call("apps", server=name)
            if result.is_error:
                t.note(f"{name}: not reachable ({result.text[:80]})")
                continue
            apps = result.data["apps"]
            t.check(f"{name}: lists apps", bool(apps))
            is_windows = configured.get(name, {}).get("platform") == "windows"
            for app in apps:
                date = app.get("modifiedAt")
                t.note(f"{name}: {app['bundleID']}", f"modifiedAt={date}")
                # A packaged Windows app (an AppUserModelID, no path) has no date by design.
                if not is_windows or has_path_id(app["bundleID"]):
                    t.check(f"{name}: {app['bundleID']} has a date", isinstance(date, int) and date > 1_500_000_000)


if __name__ == "__main__":
    main()
