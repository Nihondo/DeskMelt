#!/usr/bin/env python3
"""G-54 (Windows part): the Windows client tells the server a window's activity (`setStreamActivity`).

Runs the installed Windows client in the signed-in desktop session of a Windows host (default windows-vm, a VM),
connected to a Mac server (default mac-vm, a VM), with one remote window open. The desktop task then

  1. minimizes the client's window, restores it,
  2. switches to a new virtual desktop (Win+Ctrl+D: the window is cloaked), and closes that desktop again (Win+Ctrl+F4),

writing a mark with the time before each step. Afterwards the Mac server's log (category `capture`,
`activity A -> B`) is read and every step must have moved the stream to `suspended` and back to `active`.

  python3 -I scripts/live/windows_activity_check.py [--client-host operator@windows-vm] [--server-host operator@mac-vm]

The pairing code is read from this Mac's Keychain (as the MCP helper does), put into the desktop task's script (a
temporary file, removed afterwards) and handed to the client in DESKMELT_PAIRING_CODE; it is never printed or logged.
Not for a machine somebody is working on: it minimizes windows and switches virtual desktops.

  python3 -I scripts/live/windows_activity_check.py --steps cover

puts opaque windows over the client's window (phase B, "covered by other windows"): half of it, all of it by a see-through window,
all of it by one solid window, all of it by two solid halves; only the last two may stop the stream.

  python3 -I scripts/live/windows_activity_check.py --steps lock

instead turns the display off and on again (SC_MONITORPOWER) and then LOCKS the session; `--steps display` does only that display step
(SC_MONITORPOWER). **It does not produce a display-state notification** (checked on windows-vm and on windows-pc, 2026-11-19:
a window registered for GUID_CONSOLE_DISPLAY_STATE got none, so the client has nothing to react to); a real display-off
(idle timeout) is needed for that; the run waits for a person to
unlock it (up to --unlock-wait seconds) and then checks the log. Only on a machine whose console somebody can unlock.
Evidence: docs/tests/windows-activity-<client>-<date>/.
"""
import argparse
import datetime
import pathlib
import re
import subprocess
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
from testlib import DesktopTask, Run, run, ssh
from testlib.lab import add_device_argument  # noqa: E402

KEYCHAIN_SERVICE = "com.dmng.deskmelt.DeskMeltClient.pairingCode"

STEPS = {
    "window": r"""if ($windows.Count -gt 0) {
  Start-Sleep 5
  # The window that shows the picture may not be the one that was there first: ask again.
  $windows = @([W]::Windows($client.Id))
  Mark ('windows-now ' + (($windows | ForEach-Object { [W]::Describe($_) }) -join ' | '))
  Mark 'minimize';      foreach ($h in $windows) { [void][W]::ShowWindow($h, 6) };   Start-Sleep 1
  Mark ('after-minimize ' + (($windows | ForEach-Object { [W]::Describe($_) }) -join ' | '));  Start-Sleep 3
  Mark 'restore';       foreach ($h in $windows) { [void][W]::ShowWindow($h, 9) };   Start-Sleep 1
  Mark ('after-restore ' + (($windows | ForEach-Object { [W]::Describe($_) }) -join ' | '));   Start-Sleep 3
  Mark 'new-desktop';   [W]::Chord([byte[]](0x5B, 0x11, 0x44));                     Start-Sleep 4
  Mark 'close-desktop'; [W]::Chord([byte[]](0x5B, 0x11, 0x73));                     Start-Sleep 4
  Mark 'end'
}
""",
    "cover": r"""if ($windows.Count -gt 0) {
  Add-Type -AssemblyName System.Windows.Forms
  Start-Sleep 5
  $windows = @([W]::Windows($client.Id))
  # PowerShell names are not case sensitive: `$r` and `$R` would be one variable. Hence the longer names.
  $frame = [W]::Rect($windows[0])
  $pad = 16
  Mark ("window-rect {0},{1},{2},{3}" -f $frame[0], $frame[1], $frame[2], $frame[3])
  function Cover($left, $top, $right, $bottom, $opacity) {
    $f = New-Object System.Windows.Forms.Form
    # A form that is not in the taskbar gets WS_EX_TOOLWINDOW, which the client does not trust to hide anything: a plain window.
    $f.FormBorderStyle = 'None'; $f.StartPosition = 'Manual'; $f.BackColor = [System.Drawing.Color]::Black
    $f.Location = New-Object System.Drawing.Point($left, $top); $f.Size = New-Object System.Drawing.Size(($right - $left), ($bottom - $top))
    $f.Opacity = $opacity; $f.TopMost = $true
    $f.Show(); $f
  }
  function Hold($seconds) { $end = (Get-Date).AddSeconds($seconds); while ((Get-Date) -lt $end) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 50 } }
  $coverLeft = $frame[0] - $pad; $coverTop = $frame[1] - $pad; $coverRight = $frame[2] + $pad; $coverBottom = $frame[3] + $pad
  $coverMiddle = [int](($coverLeft + $coverRight) / 2)
  Mark 'partial';      $a = Cover $coverLeft $coverTop $coverMiddle $coverBottom 1.0;                                  Hold 5; $a.Close(); Mark 'partial-end';      Hold 3
  Mark 'translucent';  $a = Cover $coverLeft $coverTop $coverRight $coverBottom 0.5;                                  Hold 5; $a.Close(); Mark 'translucent-end';  Hold 3
  Mark 'full';         $a = Cover $coverLeft $coverTop $coverRight $coverBottom 1.0;                                  Hold 3; [W]::Above($windows[0]) | Set-Content -Encoding utf8 "$Out\above-full.txt"; Hold 2; $a.Close(); Mark 'full-end';         Hold 3
  Mark 'halves';       $a = Cover $coverLeft $coverTop $coverMiddle $coverBottom 1.0; $b = Cover $coverMiddle $coverTop $coverRight $coverBottom 1.0;     Hold 5; $a.Close(); $b.Close(); Mark 'halves-end'; Hold 3
  Mark 'end'
}
""",
    "soak": r"""if ($windows.Count -gt 0) {
  Add-Type -AssemblyName System.Windows.Forms
  Start-Sleep 5
  $windows = @([W]::Windows($client.Id))
  $frame = [W]::Rect($windows[0])
  Mark ("window-rect {0},{1},{2},{3}" -f $frame[0], $frame[1], $frame[2], $frame[3])
  function Hold($seconds) { $end = (Get-Date).AddSeconds($seconds); while ((Get-Date) -lt $end) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 50 } }
  # An ordinary window with a title bar (in the taskbar, so not a tool window), as a user's program would be.
  function Ordinary($left, $top, $width, $height, $state) {
    $f = New-Object System.Windows.Forms.Form
    $f.StartPosition = 'Manual'; $f.Location = New-Object System.Drawing.Point($left, $top); $f.Size = New-Object System.Drawing.Size($width, $height)
    $f.WindowState = $state; $f.Text = 'DeskMelt soak test window'
    $f.Show(); $f.Activate(); $f
  }
  $centerLeft = [int](($frame[0] + $frame[2]) / 2) - 150; $centerTop = [int](($frame[1] + $frame[3]) / 2) - 100
  for ($n = 1; $n -le __CYCLES__; $n++) {
    Mark "cycle-$n"
    # Must NOT stop the stream: a small window in the middle, the Start menu, an Alt+Tab.
    Mark "small-$n";   $a = Ordinary $centerLeft $centerTop 300 200 'Normal';                    Hold 4; $a.Close(); Mark "small-$n-end";  Hold 2
    Mark "start-$n";   [W]::Chord([byte[]](0x5B));                                               Hold 3; [W]::Chord([byte[]](0x1B)); Mark "start-$n-end"; Hold 2
    # Alt+Tab goes to whatever window was used last; on a desktop that has another window which is large (a terminal), that hides
    # the client for real. So what is in front decides what is expected: `alttab-covered` (it must stop) or `alttab-open` (it must not).
    Mark "alttab-$n";  [W]::Chord([byte[]](0x12, 0x09));                                         Hold 1.5
    $hides = [W]::ForegroundHides($client.Id, $frame[0], $frame[1], $frame[2], $frame[3])
    if ($n -le 2) { ([W]::Foreground() + "`n" + [W]::Above($windows[0])) | Set-Content -Encoding utf8 "$Out\above-alttab-$n.txt" }
    if ($hides -eq 1) { Mark "alttab-covered-$n" } else { Mark "alttab-open-$n" }
    Hold 1.5
    if ($hides -ne 2) { [W]::Chord([byte[]](0x12, 0x09)); Hold 2.5 }
    Mark "alttab-$n-end"; Hold 2
    # MUST stop it, and give it back: a maximized ordinary window.
    Mark "max-$n";     $b = Ordinary 0 0 600 400 'Maximized';                                    Hold 4; $b.Close(); Mark "max-$n-end";    Hold 3
    # Not decided in advance (is the Task View a cover?): only written down.
    Mark "taskview-$n"; [W]::Chord([byte[]](0x5B, 0x09));                                        Hold 3; [W]::Chord([byte[]](0x1B)); Mark "taskview-$n-end"; Hold 3
  }
  Mark 'end'
}
""",
    "display": r"""if ($windows.Count -gt 0) {
  Start-Sleep 5
  Mark 'display-off';  [W]::DisplayOff();  Start-Sleep 5
  Mark 'display-on';   [W]::Wake();        Start-Sleep 5
  Mark 'end'
}
""",
    "lock": r"""if ($windows.Count -gt 0) {
  Start-Sleep 5
  Mark 'display-off';  [W]::DisplayOff();  Start-Sleep 5
  Mark 'display-on';   [W]::Wake();        Start-Sleep 5
  Mark 'lock';         [void][W]::LockWorkStation()
  for ($i = 0; $i -lt 20 -and -not (IsLocked); $i++) { Start-Sleep -Milliseconds 500 }
  Mark ('locked ' + (IsLocked))
  Start-Sleep 8
  for ($i = 0; $i -lt __UNLOCK__ -and (IsLocked); $i++) { Start-Sleep 1 }
  Mark ('unlocked ' + (-not (IsLocked)))
  Start-Sleep 6
  Mark 'end'
}
""",
}

SCRIPT = r"""param($Out)
$ErrorActionPreference = 'Stop'
# Whatever stops the script is written down, and the run is marked finished (otherwise it waits and shows nothing).
trap { ($_ | Out-String) | Set-Content -Encoding utf8 "$Out\error.txt"; 'done' | Set-Content "$Out\done.txt"; break }
$env:DESKMELT_PAIRING_CODE = '__CODE__'
# While the session is locked the lock screen (LogonUI.exe) runs, and it does not otherwise (checked on windows-vm: 1 while
# locked, 0 after the unlock). OpenInputDesktop looked like the way but succeeded for a program of the user while locked.
function IsLocked { @(Get-Process LogonUI -ErrorAction SilentlyContinue).Count -gt 0 }
function Mark($name) { ('{0:o} {1}' -f [DateTime]::UtcNow, $name) | Add-Content -Encoding utf8 "$Out\marks.txt" }
Add-Type @"
using System; using System.Runtime.InteropServices; using System.Collections.Generic;
public static class W {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  public struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  public static int[] Rect(IntPtr h) { RECT r; GetWindowRect(h, out r); return new int[] { r.Left, r.Top, r.Right, r.Bottom }; }
  [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr h, uint cmd);
  [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")] public static extern IntPtr GetWindowLongPtr(IntPtr h, int index);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr h, System.Text.StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern int GetWindowRgnBox(IntPtr h, out RECT r);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int attr, out int value, int size);
  // The windows above h in the z order, nearest first, with what decides whether the client trusts them to hide what is behind.
  public static string Above(IntPtr h) {
    var sb = new System.Text.StringBuilder();
    IntPtr w = GetWindow(h, 3); int n = 0;
    while (w != IntPtr.Zero && n++ < 40) {
      var cls = new System.Text.StringBuilder(64); GetClassName(w, cls, 64);
      long ex = GetWindowLongPtr(w, -20).ToInt64(); RECT r; GetWindowRect(w, out r); RECT rb; int region = GetWindowRgnBox(w, out rb);
      int cloaked, backdrop, hostBackdrop; int c1 = DwmGetWindowAttribute(w, 13, out cloaked, 4); int c2 = DwmGetWindowAttribute(w, 38, out backdrop, 4); int c3 = DwmGetWindowAttribute(w, 17, out hostBackdrop, 4);
      sb.AppendFormat("{0} vis={1} icon={2} ex=0x{3:X} (layered={4} transparent={5} tool={6}) rgn={7} cloaked={8}/{9} backdrop={10}/{11} host={12}/{13} rect={14},{15},{16},{17}\n",
        cls, IsWindowVisible(w), IsIconic(w), ex, (ex & 0x80000) != 0, (ex & 0x20) != 0, (ex & 0x80) != 0, region, cloaked, c1 == 0, backdrop, c2 == 0, hostBackdrop, c3 == 0, r.Left, r.Top, r.Right, r.Bottom);
      w = GetWindow(w, 3);
    }
    return sb.ToString();
  }
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  public static string Foreground() { IntPtr f = GetForegroundWindow(); var cls = new System.Text.StringBuilder(64); GetClassName(f, cls, 64); RECT r; GetWindowRect(f, out r); return "foreground " + cls + " '" + Describe(f) + "' rect=" + r.Left + "," + r.Top + "," + r.Right + "," + r.Bottom; }
  // 1 when another process's window is in front and its rectangle holds the given one (it may really hide it), 0 when it does not, 2 when the process is the given one.
  public static int ForegroundHides(uint pid, int l, int t, int r, int b) {
    IntPtr f = GetForegroundWindow(); uint p; GetWindowThreadProcessId(f, out p); if (p == pid) return 2;
    RECT x; GetWindowRect(f, out x); return (x.Left <= l && x.Top <= t && x.Right >= r && x.Bottom >= b) ? 1 : 0;
  }
  [DllImport("user32.dll")] public static extern IntPtr GetDesktopWindow();
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool LockWorkStation();
  [DllImport("user32.dll")] public static extern IntPtr OpenInputDesktop(uint flags, bool inherit, uint access);
  [DllImport("user32.dll")] public static extern bool CloseDesktop(IntPtr h);
  public static void DisplayOff() { SendMessage(GetDesktopWindow(), 0x0112, (IntPtr)0xF170, (IntPtr)2); }
  public static void Wake() { mouse_event(1, 1, 1, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(100); mouse_event(1, -1, -1, 0, UIntPtr.Zero); }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
  public static string Describe(IntPtr h) { var b = new System.Text.StringBuilder(80); GetWindowText(h, b, 80); return (IsIconic(h) ? "iconic" : "shown") + ":" + b.ToString(); }
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  public static List<IntPtr> Windows(uint pid) {
    var r = new List<IntPtr>();
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid && IsWindowVisible(h)) r.Add(h); return true; }, IntPtr.Zero);
    return r;
  }
  public static void Chord(byte[] keys) {
    foreach (var k in keys) keybd_event(k, 0, 0, UIntPtr.Zero);
    System.Threading.Thread.Sleep(150);
    for (int i = keys.Length - 1; i >= 0; i--) keybd_event(keys[i], 0, 2, UIntPtr.Zero);
  }
}
"@
[void][W]::SetProcessDPIAware()
$client = Start-Process -FilePath '__CLIENT__' -ArgumentList '--host','__HOST__','--open','__OPEN__','--exit-after','__EXIT__' -PassThru
$windows = @()
for ($i = 0; $i -lt 30 -and $windows.Count -eq 0; $i++) { Start-Sleep -Milliseconds 500; $windows = @([W]::Windows($client.Id)) }
Mark ("windows-found {0}" -f $windows.Count)
__STEPS__
[void]$client.WaitForExit(__WAIT__)
if (-not $client.HasExited) { Stop-Process -Id $client.Id -Force }
'done' | Set-Content "$Out\done.txt"
"""


def pairing_code(host_port):
    p = subprocess.run(["security", "find-generic-password", "-s", KEYCHAIN_SERVICE, "-a", host_port, "-w"],
                       capture_output=True, text=True)
    code = p.stdout.strip()
    return code if p.returncode == 0 and re.fullmatch(r"[A-Za-z0-9-]+", code) else None


def parse_marks(text):
    marks = {}
    for line in text.splitlines():
        stamp, _, name = line.strip().partition(" ")
        if stamp and name:
            marks[name.split()[0]] = datetime.datetime.fromisoformat(stamp.rstrip("Z")[:26] + "+00:00")
    return marks


def parse_activity(log_text):
    """[(utc time, 'active -> suspended'), ...] from `log show` lines."""
    out = []
    for line in log_text.splitlines():
        m = re.match(r"(\d{4}-\d\d-\d\d \d\d:\d\d:\d\d\.\d+)([+-]\d{4}).*activity (\w+) -> (\w+)", line)
        if m:
            when = datetime.datetime.strptime(m.group(1)[:26] + m.group(2), "%Y-%m-%d %H:%M:%S.%f%z")
            out.append((when.astimezone(datetime.timezone.utc), f"{m.group(3)} -> {m.group(4)}"))
    return out


def main():
    ap = argparse.ArgumentParser()
    add_device_argument(ap, "--client-host", "windows-vm", "ssh")
    add_device_argument(ap, "--client-path", "windows-vm", "client_path")
    add_device_argument(ap, "--server-host", "mac-vm", "ssh", help="ssh target of the Mac server (to read its log)")
    add_device_argument(ap, "--server", "mac-vm", "address", help="the server's address for the client")
    ap.add_argument("--port", type=int, default=47800)
    ap.add_argument("--open", default="名称未設定", help="text in the title or app name of an existing remote window")
    ap.add_argument("--steps", choices=sorted(STEPS), default="window",
                    help="window: minimize/restore and a new virtual desktop; cover: other windows over it; display: display off/on only; lock: display off/on, then lock the session; soak: minutes of ordinary use (small windows, Start menu, Alt+Tab, maximized windows, Task View)")
    ap.add_argument("--cycles", type=int, default=12, help="soak: how many rounds of about 28 seconds")
    ap.add_argument("--unlock-wait", type=int, default=240, help="lock: seconds to wait for a person to unlock")
    args = ap.parse_args()
    name = args.client_host.split("@")[-1]
    is_lock = args.steps == "lock"
    with Run(f"windows-activity-{args.steps}-{name}" if args.steps != "window" else f"windows-activity-{name}",
             date=datetime.date.today().strftime("%Y%m%d")) as t:
        code = pairing_code(f"{args.server}:{args.port}")
        t.check("pairing code readable from the Keychain", code is not None)
        if code is None:
            return
        # What an earlier run of this script left in the evidence folder would be read as this run's.
        for stale in ("marks.txt", "error.txt", "done.txt", "above-full.txt", "above-alttab-1.txt", "above-alttab-2.txt", "server-activity.log"):
            (pathlib.Path(t.dir) / stale).unlink(missing_ok=True)
        # The client ends itself `--exit-after` seconds after it starts, which has to cover the longest wait.
        exit_after = (40 + args.unlock_wait if is_lock else 40 + 30 * args.cycles if args.steps == "soak"
                      else 75 if args.steps == "cover" else 50)
        script = (SCRIPT.replace("__STEPS__", STEPS[args.steps].replace("__UNLOCK__", str(args.unlock_wait)))
                  .replace("__CYCLES__", str(args.cycles)).replace("__CODE__", code).replace("__CLIENT__", args.client_path)
                  .replace("__HOST__", args.server).replace("__OPEN__", args.open)
                  .replace("__EXIT__", str(exit_after)).replace("__WAIT__", str((exit_after + 20) * 1000)))
        started = datetime.datetime.now(datetime.timezone.utc)
        with DesktopTask(args.client_host, script, log=t.log, time_limit_minutes=(exit_after // 60) + 3) as task:
            task.start()
            finished = task.wait("done.txt", exit_after + 60)
            t.check("desktop task finished", finished)
            if finished:
                task.fetch(t.dir)
        error_path = pathlib.Path(t.dir) / "error.txt"
        if error_path.exists():
            t.note("script error", error_path.read_text(encoding="utf-8-sig")[:700])
            t.check("the script ran without an error", False)
            return
        marks_path = pathlib.Path(t.dir) / "marks.txt"
        if not marks_path.exists():
            t.check("marks written", False)
            return
        marks = parse_marks(marks_path.read_text(encoding="utf-8-sig"))
        t.note("marks", ", ".join(marks))
        t.note("marks text", marks_path.read_text(encoding="utf-8-sig").replace("\r", "").strip().replace("\n", " // "))
        first_step = {"lock": "lock", "display": "display-off", "cover": "partial", "soak": "cycle-1"}.get(args.steps, "minimize")
        t.check("the client opened a window", first_step in marks or "display-off" in marks)
        if "end" not in marks:
            return
        log = ssh(args.server_host,
                  f"/usr/bin/log show --info --last {max(5, exit_after // 60 + 4)}m --predicate "
                  "'subsystem == \"com.dmng.deskmelt.DeskMeltServer\" AND category == \"capture\"' | /usr/bin/grep 'activity '",
                  timeout=120, check=False)
        (pathlib.Path(t.dir) / "server-activity.log").write_text(log, encoding="utf-8")
        events = [e for e in parse_activity(log) if e[0] >= started]
        t.note("server activity since the start", "; ".join(f"{w:%H:%M:%S} {c}" for w, c in events))
        slack = datetime.timedelta(seconds=1.5)

        def seen(change, start, end):
            return any(c.endswith(change) and marks[start] - slack <= w <= marks[end] + slack for w, c in events)

        if args.steps == "cover":
            def moved(start, end):
                """Any change of the stream's activity between two marks."""
                return any(marks[start] - slack <= w <= marks[end] + slack for w, _ in events)

            t.check("half covered: nothing changes", not moved("partial", "partial-end"))
            t.check("see-through window over all of it: nothing changes", not moved("translucent", "translucent-end"))
            t.check("a solid window over all of it -> suspended", seen("-> suspended", "full", "full-end"))
            t.check("uncovered -> active", seen("-> active", "full-end", "halves"))
            t.check("two solid halves over all of it -> suspended", seen("-> suspended", "halves", "halves-end"))
            t.check("uncovered again -> active", seen("-> active", "halves-end", "end"))
        elif args.steps == "soak":
            def within(start, end):
                return [(w, c) for w, c in events if marks[start] - slack <= w <= marks[end] + slack]

            for kind in ("small", "start"):
                moved = [n for n in range(1, args.cycles + 1) if within(f"{kind}-{n}", f"{kind}-{n}-end")]
                t.check(f"{kind}: the stream never changed (rounds that changed: {moved})", not moved)
            covered = [n for n in range(1, args.cycles + 1) if f"alttab-covered-{n}" in marks]
            opened = [n for n in range(1, args.cycles + 1) if f"alttab-open-{n}" in marks]
            t.note("alttab rounds that put a window over the client / did not", f"{covered} / {opened}")
            changed = [n for n in opened if within(f"alttab-{n}", f"alttab-{n}-end")]
            t.check(f"alttab to a window that does not cover it: the stream never changed (rounds that changed: {changed})", not changed)
            t.check("alttab to a window that covers it: stopped and given back (if there was one)",
                    all(any(c.endswith("-> suspended") for _, c in within(f"alttab-{n}", f"alttab-{n}-end")) and
                        any(c.endswith("-> active") for _, c in within(f"alttab-covered-{n}", f"alttab-{n}-end")) for n in covered))
            t.check("max: every maximized window stopped the stream",
                    all(any(c.endswith("-> suspended") for _, c in within(f"max-{n}", f"max-{n}-end")) for n in range(1, args.cycles + 1)))
            t.check("max: every one gave it back (active again before the next round)",
                    all(any(c.endswith("-> active") for _, c in within(f"max-{n}-end", f"taskview-{n}")) for n in range(1, args.cycles + 1)))
            for n in range(1, args.cycles + 1):
                t.note(f"taskview-{n}", ", ".join(c for _, c in within(f"taskview-{n}", f"taskview-{n}-end")) or "no change")
            t.check("the last change was to active (nothing stays stopped)", bool(events) and events[-1][1].endswith("-> active"))
        elif args.steps == "display":
            # On a real PC; a VM's display does not report this (windows-vm: no change).
            t.check("display off -> suspended", seen("-> suspended", "display-off", "display-on"))
            t.check("display on -> active", seen("-> active", "display-on", "end"))
        elif is_lock:
            t.check("the session was locked", "locked" in marks and "True" in marks_path.read_text(encoding="utf-8-sig").split("locked")[1][:12])
            # A VM's virtual display may not report "display off" at all (windows-vm does not: no change in the log), so these two
            # are noted, not checked; on a real PC they would show that the client handles GUID_CONSOLE_DISPLAY_STATE.
            t.note("display off -> suspended", seen("-> suspended", "display-off", "display-on"))
            t.note("display on -> active", seen("-> active", "display-on", "lock"))
            t.check("lock -> suspended", seen("-> suspended", "lock", "locked"))
            # The person may unlock before the script notices it (it looks every second, after a fixed wait): any return to
            # active between the lock and the end counts.
            t.check("unlock -> active", seen("-> active", "locked", "end"))
        else:
            t.check("minimize -> suspended", seen("-> suspended", "minimize", "restore"))
            t.check("restore -> active", seen("-> active", "restore", "new-desktop"))
            t.check("new virtual desktop -> suspended", seen("-> suspended", "new-desktop", "close-desktop"))
            t.check("back on the first desktop -> active", seen("-> active", "close-desktop", "end"))


if __name__ == "__main__":
    main()
