#!/usr/bin/env python3
"""G-33 N-01 on the DEPLOYED Windows server: an identical toast must not be pressed by a stale open.

Owned Calculator toasts A then B (same title and body, different tags) are shown in the desktop
session; A is removed after it was forwarded. `open_notification(A)` must not press B (B stays in the
toast history); as a control `open_notification(B)` must consume B. Same private MCP config as
w71_unpinned_check.py (Calculator AUMID + ApplicationFrameHost.exe allowed). Cleans up its toasts and
the Calculator window it opened; refuses to run if Calculator is already running.

  python3 -I scripts/live/g33_identical_check.py --server windows-pc --config <private config>
"""
import argparse
import datetime
import pathlib
import sys
import tempfile
import time
import uuid

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from testlib import DesktopTask, Ledger, McpClient, Preserve, Run, ps, wait_until, windows_pids  # noqa: E402
from testlib.lab import device_name  # noqa: E402
from w71_unpinned_check import AUMID, HOST, REMOVE, TOAST, fill  # noqa: E402

HISTORY = r"""param($Out)
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType=WindowsRuntime]|Out-Null
$h=[Windows.UI.Notifications.ToastNotificationManager]::History.GetHistory('@AUMID@')|Where-Object {$_.Group -eq '@GROUP@'}|ForEach-Object {$_.Tag}
($h -join ',')|Set-Content (Join-Path $Out 'history.txt')
'ok'|Set-Content (Join-Path $Out 'done.txt')
"""


def desktop(script, log, fetch=None):
    with DesktopTask(HOST, script, log=log) as task:
        task.start()
        task.wait("done.txt", 40)
        if fetch:
            with tempfile.TemporaryDirectory() as d:
                task.fetch(d)
                return (pathlib.Path(d) / fetch).read_text(encoding="utf-8-sig").strip()


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", type=device_name, default=device_name("windows-pc"))
    ap.add_argument("--config")
    args = ap.parse_args()
    if not HOST:
        ap.error("configure windows-pc.ssh in Config/LiveTest.local.json")
    srv = args.server
    run_id = uuid.uuid4().hex[:8]
    title, body_tags = f"DM G33 {run_id}", (f"a{run_id}", f"b{run_id}")
    group = "DeskMeltW71-" + body_tags[0]  # fill() derives the group from the tag: keep one group for both
    with Run(f"g33-identical-deployed-{srv}", date=datetime.date.today().strftime("%Y%m%d")) as t, \
            McpClient.installed(config=args.config, timeout=60) as mcp, Ledger(log=t.log) as owned:
        keep = Preserve(lambda: windows_pids(HOST, ["deskmelt-server", "deskmelt", "explorer"]), log=t.log)
        running = ps(HOST, "[bool](Get-Process -Name CalculatorApp -EA SilentlyContinue)", log=t.log)
        t.check("Calculator not running before", running == "False", running)
        if running != "False":
            return

        def show(tag):
            s = fill(TOAST, tag, title).replace("DeskMeltW71-" + tag, group)
            desktop(s, t.log)

        def remove(tag):
            desktop(fill(REMOVE, tag, title).replace("DeskMeltW71-" + tag, group), t.log)

        def history():
            s = fill(HISTORY, "x", title).replace("DeskMeltW71-x", group)
            return [x for x in desktop(s, t.log, "history.txt").split(",") if x]

        def forwarded(known):
            ns = mcp.call("notifications", server=srv).require_ok().data["notifications"]
            return [n for n in ns if n["id"] not in known and n.get("title") == title]
        for tag in body_tags:
            owned.add(f"toast {tag}", lambda tag=tag: remove(tag))
        wins0 = {w["windowID"] for w in mcp.call("windows", server=srv).require_ok().data["windows"]}

        def close_new():
            for w in mcp.call("windows", server=srv).require_ok().data["windows"]:
                if w["windowID"] not in wins0:
                    mcp.call("close_window", server=srv, window_id=w["windowID"])
        owned.add("calculator window", close_new)

        t.phase("A forwarded, removed; identical B forwarded")
        show(body_tags[0])
        a = wait_until(lambda: forwarded(set()), timeout=30, what="A")[0]["id"]
        remove(body_tags[0])
        time.sleep(8)
        show(body_tags[1])
        b = wait_until(lambda: forwarded({a}), timeout=30, what="B")[0]["id"]
        t.note("ids", {"A": a, "B": b})
        t.check("distinct ids", a != b, f"{a} / {b}")
        h0 = history()
        t.check("B visible, A gone before the open", h0 == [body_tags[1]], str(h0))

        t.phase("open(A): B must stay")
        mcp.call("open_notification", server=srv, id=a).require_ok()
        time.sleep(3)
        h1 = history()
        t.check("B not pressed by the stale open(A)", h1 == [body_tags[1]], str(h1))

        t.phase("control: open(B) consumes B")
        mcp.call("open_notification", server=srv, id=b).require_ok()
        time.sleep(3)
        h2 = history()
        t.check("open(B) pressed B (control)", h2 == [], str(h2))
        t.phase("verify originals")
        same, before, after = keep.verify()
        t.check("original PIDs unchanged", same, f"{before} -> {after}")
    sys.exit(1 if t.failed or owned.errors else 0)


if __name__ == "__main__":
    main()
