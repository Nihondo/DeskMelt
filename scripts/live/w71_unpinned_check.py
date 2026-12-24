#!/usr/bin/env python3
"""W-71 / G-34 on the DEPLOYED Windows server: a toast of an unpinned, stopped packaged app (Calculator).

An owned toast with Calculator's AUMID is shown in the signed-in desktop session (DesktopTask), the
MCP helper (a normal client of the deployed server) receives it as a notification, and
`open_notification` must start Calculator and return its window. Only objects this script created are
touched: the toast (removed at the end) and the Calculator window it opened (closed at the end).
Refuses to run if Calculator is already running. The MCP config must allow Calculator's AUMID and
ApplicationFrameHost.exe (use a private --config; do not widen the user's own config). The original server/client PIDs are verified after.

  python3 -I scripts/live/w71_unpinned_check.py --server windows-pc
"""
import argparse
import datetime
import pathlib
import sys
import time
import uuid

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
from testlib import DesktopTask, Ledger, McpClient, Preserve, Run, ps, wait_until, windows_pids  # noqa: E402
from testlib.lab import device_name, device_value  # noqa: E402

AUMID = "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"
HOST = device_value("windows-pc", "ssh")

TOAST = r"""param($Out)
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType=WindowsRuntime]|Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType=WindowsRuntime]|Out-Null
$xml=New-Object Windows.Data.Xml.Dom.XmlDocument
$xml.LoadXml('<toast duration="long"><visual><binding template="ToastGeneric"><text>@TITLE@</text><text>w71 deployed check</text></binding></visual></toast>')
$n=New-Object Windows.UI.Notifications.ToastNotification $xml;$n.Tag='@TAG@';$n.Group='@GROUP@'
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('@AUMID@').Show($n)
'ok'|Set-Content (Join-Path $Out 'done.txt')
"""
REMOVE = r"""param($Out)
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType=WindowsRuntime]|Out-Null
[Windows.UI.Notifications.ToastNotificationManager]::History.Remove('@TAG@','@GROUP@','@AUMID@')
'ok'|Set-Content (Join-Path $Out 'done.txt')
"""


def fill(script, tag, title):
    for k, v in (("@TITLE@", title), ("@TAG@", tag), ("@GROUP@", "DeskMeltW71-" + tag), ("@AUMID@", AUMID)):
        script = script.replace(k, v)
    return script


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", type=device_name, default=device_name("windows-pc"))
    ap.add_argument("--config")
    ap.add_argument("--binary", help="deskmelt-mcp to use instead of the installed helper (e.g. a build with the `result` of open_notification)")
    ap.add_argument("--remove-first", action="store_true", help="remove the toast before opening (the server then launches the app instead of pressing the toast)")
    args = ap.parse_args()
    if not HOST:
        ap.error("configure windows-pc.ssh in Config/LiveTest.local.json")
    srv = args.server
    tag = uuid.uuid4().hex[:10]
    title = f"DM W71 {tag}"
    with Run(f"w71-deployed-unpinned-{srv}" + ("-removed" if args.remove_first else ""), date=datetime.date.today().strftime("%Y%m%d")) as t, \
            (McpClient([args.binary] + (["--config", args.config] if args.config else []), timeout=60) if args.binary
             else McpClient.installed(config=args.config, timeout=60)) as mcp, Ledger(log=t.log) as owned:
        keep = Preserve(lambda: windows_pids(HOST, ["deskmelt-server", "deskmelt", "explorer"]), log=t.log)
        running = ps(HOST, "[bool](Get-Process -Name Calculator*,CalculatorApp* -EA SilentlyContinue)", log=t.log)
        t.check("Calculator not running before", running == "False", running)
        if running != "False":
            return
        t.phase("show an owned Calculator toast")
        before = {n.get("id") for n in mcp.call("notifications", server=srv).require_ok().data["notifications"]}
        owned.add("toast", lambda: _run(REMOVE, tag, title, t))
        _run(TOAST, tag, title, t)

        def received():
            ns = mcp.call("notifications", server=srv).require_ok().data["notifications"]
            return [n for n in ns if n.get("id") not in before and title in str(n)]
        got = wait_until(received, timeout=30, what="forwarded notification")
        note = got[0]
        t.note("notification", note)
        t.check("notification forwarded", True, str(note.get("id")))

        t.phase("open it")
        wins_before = {w["windowID"] for w in mcp.call("windows", server=srv).require_ok().data["windows"]}
        if args.remove_first:
            _run(REMOVE, tag, title, t)
            time.sleep(2)
        started = time.monotonic()
        res = mcp.call("open_notification", server=srv, id=note["id"], timeout_ms=20000)
        t.note("open_notification_seconds", round(time.monotonic() - started, 2))
        t.note("open_result", res.data if res.data is not None else res.text)
        t.check("open_notification ok", not res.is_error, res.text[:200] if res.is_error else "")
        # UWP windows are owned by ApplicationFrameHost.exe: the MCP allowlist must include it.
        def appeared():
            ws = mcp.call("windows", server=srv).require_ok().data["windows"]
            return [w for w in ws if w["windowID"] not in wins_before]
        try:
            new = wait_until(appeared, timeout=20, interval=1.0, what="Calculator window")
        except TimeoutError:
            new = []
        t.note("new_windows", new)
        for w in new:
            wid = w["windowID"]
            owned.add(f"window {wid}", lambda wid=wid: mcp.call("close_window", server=srv, window_id=wid))
        t.check("a new window opened", len(new) == 1, str(len(new)))
        # The helper reports the server's answer (`notificationOpened`) since 2026-11-16; an older helper has no `result`.
        answer = (res.data or {}).get("result") if isinstance(res.data, dict) else None
        if answer is not None:
            t.check("answer reports the window the server chose", bool(answer.get("answered")) and bool(new)
                    and answer.get("windowID") == new[0]["windowID"], str(answer))
        t.check("it is Calculator", bool(new) and any(k in str(new[0].get("title", "")) for k in ("電卓", "Calculator")), str(new[:1]))
        t.phase("verify originals")
        time.sleep(1)
        same, b, a = keep.verify()
        t.check("original server/client/explorer PIDs unchanged", same, f"{b} -> {a}")
    sys.exit(1 if t.failed or owned.errors else 0)


def _run(script, tag, title, t):
    with DesktopTask(HOST, fill(script, tag, title), log=t.log) as task:
        task.start()
        task.wait("done.txt", 40)


if __name__ == "__main__":
    main()
