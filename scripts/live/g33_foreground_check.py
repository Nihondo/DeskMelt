#!/usr/bin/env python3
"""G-33 N-02 on the DEPLOYED Windows server: the front window is remembered BEFORE the toast is pressed.

Two owned Calculator windows are started (Calculator must not be running), one of them in front. An owned
Calculator toast is shown and forwarded; `open_notification` presses it. A helper in the desktop session brings the
OTHER window to the front the moment the toast is consumed (the press). The server must answer with that window
(`result.windowID`) and, because the pre-press front window was saved, on the first poll that sees the change: the
server log line `notification <id> opened window Some(..)` follows the helper's foreground time within a poll
(~0.25 s). Without the fix the server re-read the front window on every poll, saw no change and answered only after
the 1.5 s grace. Cleans up the toast and both windows (Calculator was not running before).

  python3 -I scripts/live/g33_foreground_check.py --server windows-pc --config <private config>

The private MCP config must allow Calculator's AUMID and ApplicationFrameHost.exe (see w71_unpinned_check.py).
"""
import argparse
import datetime
import json
import pathlib
import re
import sys
import tempfile
import threading
import time
import uuid

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from testlib import DesktopTask, Ledger, McpClient, Preserve, Run, ps, wait_until, windows_pids  # noqa: E402
from testlib.lab import device_name  # noqa: E402
from w71_unpinned_check import AUMID, HOST, REMOVE, TOAST, fill  # noqa: E402

USER32 = r"""
Add-Type -TypeDefinition @'
using System;using System.Text;using System.Collections.Generic;using System.Runtime.InteropServices;
public class DmFg {
 public delegate bool EP(IntPtr h,IntPtr l);
 [DllImport("user32.dll")] public static extern bool EnumWindows(EP p,IntPtr l);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")] public static extern int GetClassName(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h,int c);
 [DllImport("user32.dll")] public static extern void keybd_event(byte v,byte s,uint f,UIntPtr e);
 public static List<long> Calculators(){
  var o=new List<long>(); EnumWindows((h,l)=>{ if(IsWindowVisible(h)){ var c=new StringBuilder(64); GetClassName(h,c,64); var t=new StringBuilder(128); GetWindowText(h,t,128);
   if(c.ToString()=="ApplicationFrameWindow" && t.ToString().Length>0 && (t.ToString()=="電卓"||t.ToString()=="Calculator")) o.Add(h.ToInt64()); } return true;},IntPtr.Zero); return o;}
 public static void Front(long h){ keybd_event(0x12,0,0,UIntPtr.Zero); keybd_event(0x12,0,2,UIntPtr.Zero); ShowWindow(new IntPtr(h),9); SetForegroundWindow(new IntPtr(h)); }
 public static long Current(){ return GetForegroundWindow().ToInt64(); }
}
'@
"""

SETUP = r"""param($Out)
""" + USER32 + r"""
$app='shell:AppsFolder\@AUMID@'
Start-Process $app; Start-Sleep -Seconds 4
Start-Process $app; Start-Sleep -Seconds 4
$all=@([DmFg]::Calculators())
if($all.Count -ne 2){ "error: $($all.Count) calculator windows"|Set-Content (Join-Path $Out 'setup.json'); 'x'|Set-Content (Join-Path $Out 'done.txt'); exit }
$cur=[DmFg]::Current()
$front=$all[0]; $other=$all[1]
[DmFg]::Front($front); Start-Sleep -Milliseconds 800
"{`"front`":$front,`"other`":$other,`"foreground`":$([DmFg]::Current())}"|Set-Content (Join-Path $Out 'setup.json')
'ok'|Set-Content (Join-Path $Out 'done.txt')
"""

# Shows the toast, then (a helper loop) brings @OTHER@ to the front the moment the toast is gone (= pressed).
TOAST_AND_HELPER = TOAST.replace("'ok'|Set-Content (Join-Path $Out 'done.txt')", r"""
Add-Type -TypeDefinition @'
using System;using System.Runtime.InteropServices;
public class DmFg2 {
 [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h,int c);
 [DllImport("user32.dll")] public static extern void keybd_event(byte v,byte s,uint f,UIntPtr e);
 public static void Front(long h){ keybd_event(0x12,0,0,UIntPtr.Zero); keybd_event(0x12,0,2,UIntPtr.Zero); ShowWindow(new IntPtr(h),9); SetForegroundWindow(new IntPtr(h)); }
}
'@
'shown'|Set-Content (Join-Path $Out 'shown.txt')
$end=(Get-Date).AddSeconds(40)
while((Get-Date) -lt $end){
  $left=[Windows.UI.Notifications.ToastNotificationManager]::History.GetHistory('@AUMID@')|Where-Object {$_.Tag -eq '@TAG@'}
  if(-not $left){ [DmFg2]::Front(@OTHER@); (Get-Date).ToString('yyyy-MM-dd HH:mm:ss.fff')|Set-Content (Join-Path $Out 'foregrounded.txt'); break }
  Start-Sleep -Milliseconds 40
}
'ok'|Set-Content (Join-Path $Out 'done.txt')
""")


def log_lines(t, note_id):
    out = ps(HOST, "$p=Join-Path $env:LOCALAPPDATA 'DeskMelt\\default\\server.log'; "
                   f"Get-Content $p -Tail 200 | Select-String 'notification {note_id} opened window'", log=t.log, check=False)
    return out.strip()


def parse_time(text):
    return datetime.datetime.strptime(text.strip()[:23], "%Y-%m-%d %H:%M:%S.%f")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", type=device_name, default=device_name("windows-pc"))
    ap.add_argument("--config")
    ap.add_argument("--binary")
    args = ap.parse_args()
    if not HOST:
        ap.error("configure windows-pc.ssh in Config/LiveTest.local.json")
    srv = args.server
    tag = uuid.uuid4().hex[:10]
    title = f"DM G33FG {tag}"
    with Run(f"g33-foreground-deployed-{srv}", date=datetime.date.today().strftime("%Y%m%d")) as t, \
            (McpClient([args.binary] + (["--config", args.config] if args.config else []), timeout=90) if args.binary
             else McpClient.installed(config=args.config, timeout=90)) as mcp, Ledger(log=t.log) as owned:
        keep = Preserve(lambda: windows_pids(HOST, ["deskmelt-server", "deskmelt", "explorer"]), log=t.log)
        running = ps(HOST, "[bool](Get-Process -Name CalculatorApp -EA SilentlyContinue)", log=t.log)
        t.check("Calculator not running before", running == "False", running)
        if running != "False":
            return
        wins0 = {w["windowID"] for w in mcp.call("windows", server=srv).require_ok().data["windows"]}

        def close_new():
            for w in mcp.call("windows", server=srv).require_ok().data["windows"]:
                if w["windowID"] not in wins0:
                    mcp.call("close_window", server=srv, window_id=w["windowID"])
            time.sleep(2)
        owned.add("calculator windows", close_new)

        t.phase("two Calculator windows, one in front")
        with DesktopTask(HOST, fill(SETUP, tag, title), log=t.log, time_limit_minutes=3) as task:
            task.start()
            t.check("setup finished", task.wait("done.txt", 60))
            files = pathlib.Path(tempfile.mkdtemp())
            task.fetch(files)
            setup = (files / "setup.json").read_text(encoding="utf-8-sig").strip()
        t.note("setup", setup)
        if not setup.startswith("{"):
            t.check("two windows", False, setup)
            return
        info = json.loads(setup)
        time.sleep(1)
        servers_wins = [w for w in mcp.call("windows", server=srv).require_ok().data["windows"]
                        if w["windowID"] not in wins0 and w.get("title") in ("電卓", "Calculator")]
        t.note("server_windows", [(w["windowID"], w.get("isFrontmost"), w.get("appName"), w.get("bundleID")) for w in servers_wins])
        t.check("server lists two Calculator windows", len(servers_wins) == 2, str(len(servers_wins)))
        front = [w for w in servers_wins if w.get("isFrontmost")]
        other = [w for w in servers_wins if not w.get("isFrontmost")]
        t.check("exactly one is in front before the press", len(front) == 1 and len(other) == 1, f"{len(front)}/{len(other)}")
        if len(front) != 1 or len(other) != 1:
            return
        expected = other[0]["windowID"]

        t.phase("toast + helper that fronts the other window when the toast is pressed")
        before = {n.get("id") for n in mcp.call("notifications", server=srv).require_ok().data["notifications"]}
        owned.add("toast", lambda: _desktop(REMOVE, tag, title, t))
        script = TOAST_AND_HELPER.replace("@OTHER@", str(info["other"]))
        helper = DesktopTask(HOST, fill(script, tag, title), log=t.log, time_limit_minutes=3)
        helper.__enter__()
        try:
            helper.start()
            note = wait_until(lambda: [n for n in mcp.call("notifications", server=srv).require_ok().data["notifications"]
                                       if n.get("id") not in before and n.get("title") == title], timeout=30, what="toast")[0]
            t.phase("press it (open_notification)")
            started = time.monotonic()
            res = mcp.call("open_notification", server=srv, id=note["id"], timeout_ms=20000)
            elapsed = time.monotonic() - started
            t.note("open_notification_seconds", round(elapsed, 2))
            answer = (res.data or {}).get("result") or {}
            t.note("answer", answer)
            helper.wait("done.txt", 45)
            files = pathlib.Path(tempfile.mkdtemp())
            helper.fetch(files)
        finally:
            helper.__exit__(None, None, None)
        t.check("the server answered", bool(answer.get("answered")), str(answer))
        t.check("answer is the window that was NOT in front before the press", answer.get("windowID") == expected,
                f"answer {answer.get('windowID')} expected {expected}")
        fg = files / "foregrounded.txt"
        t.check("helper saw the toast consumed (it was pressed)", fg.exists(), "no foregrounded.txt")
        if fg.exists():
            line = log_lines(t, note["id"])
            t.note("server_log_line", line)
            m = re.match(r"(\d{4}-\d\d-\d\d \d\d:\d\d:\d\d\.\d+)", line)
            if m:
                delta = (parse_time(m.group(1)) - parse_time(fg.read_text(encoding="utf-8-sig"))).total_seconds()
                t.note("seconds_from_foreground_to_answer", round(delta, 3))
                t.check("answered right after the front window changed (< 0.9 s; the 1.5 s grace means the old behaviour)",
                        0 <= delta < 0.9, f"{delta:.3f} s")
            else:
                t.check("server log line found", False, line or "none")
        t.phase("verify originals")
        same, b, a = keep.verify()
        t.check("original PIDs unchanged", same, f"{b} -> {a}")
    sys.exit(1 if t.failed or owned.errors else 0)


def _desktop(script, tag, title, t):
    with DesktopTask(HOST, fill(script, tag, title), log=t.log) as task:
        task.start()
        task.wait("done.txt", 40)


if __name__ == "__main__":
    main()
