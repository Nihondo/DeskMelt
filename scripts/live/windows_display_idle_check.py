#!/usr/bin/env python3
"""G-54 (Windows part): a REAL display-off (the idle timeout), seen by the Windows client and by a probe window.

`SC_MONITORPOWER` does not make Windows report a display-state change (checked on windows-pc and windows-vm, see
windows_activity_check.py), so this check makes the display really go dark: it sets the display's idle timeout to 1 minute
(AC and DC, the original values are saved first and put back at the end and, again, from this Mac), starts the installed
Windows client with one remote window open, and waits without any input for the display to turn off. A second window of the
same script is registered for GUID_CONSOLE_DISPLAY_STATE and records what Windows reports. When it reports "off" the script
wakes the display with a small mouse move, waits for "on", and restores the timeouts. Then the Mac server's log
(`activity A -> B`) must show suspended for the off period and active again after it.

  python3 -I scripts/live/windows_display_idle_check.py --client-host operator@windows-pc \\
      --client-path 'C:\\Users\\operator\\Desktop\\deskmelt.exe'

If Windows locks the session when the display goes off (windows-pc does), the run waits up to --unlock-wait seconds for a person to
unlock it. Do not touch the machine for about 90 seconds (until it is dark), and not while somebody is using it: the screen goes dark. Anything that keeps
the display on (a video playing, a presentation, a remote session sending input) stops the timeout; the script records
`powercfg /requests` and gives up after --timeout seconds.
Evidence: docs/tests/windows-display-idle-<client>-<date>/.
"""
import argparse
import datetime
import pathlib
import re
import sys

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
sys.path.insert(0, str(HERE))
from testlib import DesktopTask, Run, ssh  # noqa: E402
from testlib.lab import add_device_argument  # noqa: E402
from windows_activity_check import pairing_code, parse_activity, parse_marks  # noqa: E402

SCRIPT = r'''param($Out)
$ErrorActionPreference = 'Stop'
$env:DESKMELT_PAIRING_CODE = '__CODE__'
function Mark($name) { ('{0:o} {1}' -f [DateTime]::UtcNow, $name) | Add-Content -Encoding utf8 "$Out\marks.txt" }
Add-Type -AssemblyName System.Windows.Forms
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing -TypeDefinition @"
using System; using System.Runtime.InteropServices; using System.Windows.Forms; using System.Collections.Generic;
public class Probe : Form {
  [DllImport("user32.dll")] static extern IntPtr RegisterPowerSettingNotification(IntPtr h, ref Guid g, uint flags);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  public static int CountWindows(uint pid) {
    int n = 0;
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid && IsWindowVisible(h)) n++; return true; }, IntPtr.Zero);
    return n;
  }
  public System.Text.StringBuilder Log = new System.Text.StringBuilder();
  public int LastState = -1;
  public Probe() {
    ShowInTaskbar = false; FormBorderStyle = FormBorderStyle.None; Opacity = 0; Size = new System.Drawing.Size(1, 1); Show();
    Guid g = new Guid("6fe69556-704a-47a0-8f24-c28d936fda47");
    Log.AppendLine("registered " + (RegisterPowerSettingNotification(Handle, ref g, 0) != IntPtr.Zero));
  }
  protected override void WndProc(ref Message m) {
    if (m.Msg == 0x218 && m.WParam.ToInt64() == 0x8013) {
      LastState = Marshal.ReadByte(m.LParam, 20);
      Log.AppendLine(DateTime.UtcNow.ToString("o") + " display-state=" + LastState);
    }
    base.WndProc(ref m);
  }
  public void Wake() { mouse_event(1, 1, 1, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(100); mouse_event(1, -1, -1, 0, UIntPtr.Zero); }
}
"@
# While the session is locked the lock screen (LogonUI.exe) runs (see windows_activity_check.py).
function IsLocked { @(Get-Process LogonUI -ErrorAction SilentlyContinue).Count -gt 0 }
function Pump($seconds) { $end = (Get-Date).AddSeconds($seconds); while ((Get-Date) -lt $end) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 50 } }
function Idle-Seconds {
  $q = (powercfg /query SCHEME_CURRENT SUB_VIDEO VIDEOIDLE) -join "`n"
  $hex = [regex]::Matches($q, '0x[0-9a-fA-F]{8}') | ForEach-Object { [Convert]::ToInt32($_.Value, 16) }
  @($hex)[-2], @($hex)[-1]   # the current AC and DC indexes are the last two numbers
}
function Set-Idle($ac, $dc) {
  powercfg /setacvalueindex SCHEME_CURRENT SUB_VIDEO VIDEOIDLE $ac | Out-Null
  powercfg /setdcvalueindex SCHEME_CURRENT SUB_VIDEO VIDEOIDLE $dc | Out-Null
  powercfg /setactive SCHEME_CURRENT | Out-Null
}
$original = @(Idle-Seconds)
"{0} {1}" -f $original[0], $original[1] | Set-Content "$Out\original-idle.txt"   # AC and DC seconds, to put back by hand if need be
(powercfg /requests) -join "`n" | Set-Content -Encoding utf8 "$Out\requests-before.txt"
$client = $null
try {
  $probe = New-Object Probe
  Pump 2
  Mark ('registered ' + $probe.LastState)
  $client = Start-Process -FilePath '__CLIENT__' -ArgumentList '--host','__HOST__','--open','__OPEN__','--exit-after','__EXIT__' -PassThru
  $found = 0
  for ($i = 0; $i -lt 40 -and $found -eq 0; $i++) { Pump 0.5; $found = [Probe]::CountWindows($client.Id) }
  Mark ("windows-found $found")
  Pump 6
  Mark 'idle-timeout-set'
  Set-Idle 60 60
  $idleStarted = Get-Date
  while ($probe.LastState -ne 0 -and ((Get-Date) - $idleStarted).TotalSeconds -lt __TIMEOUT__) { Pump 1 }
  if ($probe.LastState -eq 0) {
    Mark 'display-off'
    Pump 5
    Mark 'wake'
    $probe.Wake()
    $wakeAt = Get-Date
    while ($probe.LastState -ne 1 -and ((Get-Date) - $wakeAt).TotalSeconds -lt 15) { Pump 0.5 }
    Mark ('display-on ' + $probe.LastState)
    Pump 4
    # A real PC may lock the session when the display goes off (windows-pc did): then it stays suspended until a person unlocks.
    Mark ('locked-after-wake ' + (IsLocked))
    $unlockWait = Get-Date
    while ((IsLocked) -and ((Get-Date) - $unlockWait).TotalSeconds -lt __UNLOCK__) { Pump 1 }
    Mark ('unlocked ' + (-not (IsLocked)))
    Pump 6
  } else {
    Mark 'no-display-off-seen'
  }
  Mark 'end'
} catch {
  $_ | Out-String | Set-Content -Encoding utf8 "$Out\error.txt"
} finally {
  Set-Idle $original[0] $original[1]
  Mark 'restored'
  if ($probe) { $probe.Log.ToString() | Set-Content -Encoding utf8 "$Out\probe.txt" }
}
if ($client) {
  [void]$client.WaitForExit(__WAIT__)
  if (-not $client.HasExited) { Stop-Process -Id $client.Id -Force }
}
'done' | Set-Content "$Out\done.txt"
'''


def restore(host, out_dir, log):
    """From this Mac, put the idle timeouts back from the values the script saved (a second, independent safety)."""
    saved = pathlib.Path(out_dir) / "original-idle.txt"
    if not saved.exists():
        return False
    ac, dc = (int(x) for x in saved.read_text(encoding="utf-8-sig").split()[:2])
    from testlib import ps
    ps(host, f"powercfg /setacvalueindex SCHEME_CURRENT SUB_VIDEO VIDEOIDLE {ac};"
             f"powercfg /setdcvalueindex SCHEME_CURRENT SUB_VIDEO VIDEOIDLE {dc};powercfg /setactive SCHEME_CURRENT",
       log=log, check=False)
    return True


def main():
    ap = argparse.ArgumentParser()
    add_device_argument(ap, "--client-host", "windows-pc", "ssh")
    add_device_argument(ap, "--client-path", "windows-pc", "client_path")
    add_device_argument(ap, "--server-host", "mac-vm", "ssh", help="ssh target of the Mac server (to read its log)")
    add_device_argument(ap, "--server", "mac-vm", "address", help="the server's address for the client")
    ap.add_argument("--port", type=int, default=47800)
    ap.add_argument("--open", default="名称未設定", help="text in the title or app name of an existing remote window")
    ap.add_argument("--timeout", type=int, default=110, help="seconds to wait for Windows to report the display off")
    ap.add_argument("--unlock-wait", type=int, default=180,
                    help="seconds to wait for a person to unlock if the session got locked when the display went off")
    args = ap.parse_args()
    name = args.client_host.split("@")[-1]
    with Run(f"windows-display-idle-{name}", date=datetime.date.today().strftime("%Y%m%d")) as t:
        code = pairing_code(f"{args.server}:{args.port}")
        t.check("pairing code readable from the Keychain", code is not None)
        if code is None:
            return
        exit_after = 40 + args.timeout + args.unlock_wait
        script = (SCRIPT.replace("__CODE__", code).replace("__CLIENT__", args.client_path).replace("__HOST__", args.server)
                  .replace("__OPEN__", args.open).replace("__EXIT__", str(exit_after)).replace("__TIMEOUT__", str(args.timeout)).replace("__UNLOCK__", str(args.unlock_wait))
                  .replace("__WAIT__", str((exit_after + 30) * 1000)))
        started = datetime.datetime.now(datetime.timezone.utc)
        try:
            with DesktopTask(args.client_host, script, log=t.log, time_limit_minutes=(exit_after // 60) + 3) as task:
                task.start()
                finished = task.wait("done.txt", exit_after + 90)
                t.check("desktop task finished", finished)
                task.fetch(t.dir)
        finally:
            t.check("idle timeouts put back", restore(args.client_host, t.dir, t.log))
        out = pathlib.Path(t.dir)
        for extra in ("error.txt",):
            if (out / extra).exists():
                t.note(extra, (out / extra).read_text(encoding="utf-8-sig")[:600])
        marks_path = out / "marks.txt"
        if not marks_path.exists():
            t.check("marks written", False)
            return
        text = marks_path.read_text(encoding="utf-8-sig")
        marks = parse_marks(text)
        t.note("marks text", text.replace("\r", "").strip().replace("\n", " // "))
        probe = (out / "probe.txt").read_text(encoding="utf-8-sig") if (out / "probe.txt").exists() else ""
        t.note("probe", probe.replace("\r", "").strip().replace("\n", " // "))
        t.check("the client opened a window", "windows-found" in marks and not re.search(r"windows-found 0", text))
        t.check("Windows reported the display off", "display-off" in marks)
        if "display-off" not in marks:
            t.note("requests that keep the display on", (out / "requests-before.txt").read_text(encoding="utf-8-sig")[:700]
                   if (out / "requests-before.txt").exists() else "")
            return
        log = ssh(args.server_host,
                  f"/usr/bin/log show --info --last {max(5, exit_after // 60 + 4)}m --predicate "
                  "'subsystem == \"com.dmng.deskmelt.DeskMeltServer\" AND category == \"capture\"' | /usr/bin/grep 'activity '",
                  timeout=120, check=False)
        (out / "server-activity.log").write_text(log, encoding="utf-8")
        events = [e for e in parse_activity(log) if e[0] >= started]
        t.note("server activity since the start", "; ".join(f"{w:%H:%M:%S} {c}" for w, c in events))
        slack = datetime.timedelta(seconds=1.5)

        def seen(change, start, end):
            return any(c.endswith(change) and marks[start] - slack <= w <= marks[end] + slack for w, c in events)

        t.check("display off -> suspended", seen("-> suspended", "display-off", "wake"))
        was_locked = bool(re.search(r"locked-after-wake True", text))
        t.note("locked after the wake", was_locked)
        if was_locked:
            # Stays suspended while the lock screen is up (right), and goes active when a person unlocks.
            t.check("still suspended while locked (no active before the unlock)", not seen("-> active", "wake", "locked-after-wake"))
            t.check("unlock -> active", seen("-> active", "locked-after-wake", "end") and re.search(r"unlocked True", text) is not None)
        else:
            t.check("display back on -> active", seen("-> active", "wake", "end"))


if __name__ == "__main__":
    main()
