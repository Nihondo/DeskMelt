#!/usr/bin/env python3
"""W-90: the Windows client's "Identify Keyboard" page that comes up by itself: Skip, and closing the window, both skip the keyboard.

  python3 -I scripts/live/w90_identify_skip_check.py [--client-host operator@windows-pc]

In the signed-in desktop of a Windows host, with no DeskMelt client running (a running client is never stopped: the check then
does nothing), it
  A. removes the stored result (`keyboardIdentifications`) and sets the layout to Automatic in `settings.json`, starts the
     client the way a user does (no arguments), waits for the page (the Skip button, control id 7032), clicks Skip with a real
     mouse click, and expects `keyboardIdentifications.pc.result == "skipped"` on disk, the Skip button gone (the page was
     left, the settings window stays), and no page when the client is started again;
  B. does the same but closes the settings window with WM_CLOSE (the close button) instead of Skip.
Every client it starts is stopped by its own PID. The user's `settings.json` is saved byte for byte first and written back at
the end (also after an error); the file's hash is compared before and after from outside.
Evidence: docs/tests/w90-identify-skip-<host>-<date>/.

The page only comes up when Windows does not say the keyboard is Japanese (`GetKeyboardType(0)` is not 7, the client's log
says `keyboard type N`). A PC whose first keyboard is a Japanese one (windows-pc, windows-vm) never shows it: for the check, build
the client from a COPY of the source (`git archive HEAD`, never the working tree) with `store::keyboard_is_japanese` forced to
false, with its own CARGO_TARGET_DIR (the metadata hash does not depend on the checkout's path, so building a copy into the
shared output directory leaves a patched exe there), put it in a temporary folder and pass --client-path.
"""
import argparse
import datetime
import pathlib
import re
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
from testlib import DesktopTask, Run, ps  # noqa: E402
from testlib.lab import add_device_argument  # noqa: E402

SKIP_ID = 7032  # settings_window.rs ID_IDENT_SKIP

SCRIPT = r'''param($Out)
$ErrorActionPreference = 'Stop'
$exe = '__CLIENT__'
$settings = "$env:APPDATA\DeskMelt\Client\settings.json"
$log = "$env:LOCALAPPDATA\DeskMelt\Client\client.log"
function Mark($line) { $line | Add-Content -Encoding utf8 "$Out\marks.txt" }
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
Add-Type -TypeDefinition @"
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public class W {
  public struct RECT { public int L, T, R, B; }
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr h, int id);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
  // The visible top-level window of process pid that has a visible child with the control id (a page left by the settings
  // window keeps its controls, hidden), or zero.
  public static IntPtr WithControl(uint pid, int id) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid && IsWindowVisible(h)) { IntPtr c = GetDlgItem(h, id); if (c != IntPtr.Zero && IsWindowVisible(c)) { found = h; return false; } } return true; }, IntPtr.Zero);
    return found;
  }
  public static string Windows(uint pid) {
    var all = new List<string>();
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid && IsWindowVisible(h)) { var c = new StringBuilder(64); GetClassName(h, c, 64); var t = new StringBuilder(128); GetWindowText(h, t, 128); all.Add(c + "|" + t); } return true; }, IntPtr.Zero);
    return string.Join(" ; ", all);
  }
  public static void ClickControl(IntPtr window, int id) {
    RECT r; GetWindowRect(GetDlgItem(window, id), out r);
    SetForegroundWindow(window); System.Threading.Thread.Sleep(400);
    SetCursorPos((r.L + r.R) / 2, (r.T + r.B) / 2); System.Threading.Thread.Sleep(200);
    mouse_event(2, 0, 0, 0, UIntPtr.Zero); mouse_event(4, 0, 0, 0, UIntPtr.Zero);
  }
}
"@
[void][W]::SetProcessDPIAware()
function Shot($name) {
  $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  [System.Drawing.Graphics]::FromImage($bmp).CopyFromScreen($b.Left, $b.Top, 0, 0, $bmp.Size)
  $bmp.Save("$Out\$name.png"); $bmp.Dispose()
}
function Reset-Settings {
  $j = [IO.File]::ReadAllText($settings) | ConvertFrom-Json
  $j.PSObject.Properties.Remove('keyboardIdentifications')
  $j.keyboardLayout = 'automatic'
  [IO.File]::WriteAllText($settings, ($j | ConvertTo-Json -Depth 10), (New-Object Text.UTF8Encoding $false))
}
function Pc-Result {
  $j = [IO.File]::ReadAllText($settings) | ConvertFrom-Json
  if ($j.keyboardIdentifications -and $j.keyboardIdentifications.pc) { [string]$j.keyboardIdentifications.pc.result } else { 'none' }
}
function Ask-Count { @(Select-String -Path $log -Pattern 'asking which keyboard' -ErrorAction SilentlyContinue).Count }
function Wait-Page($pid_) { for ($i = 0; $i -lt 40; $i++) { $h = [W]::WithControl([uint32]$pid_, __SKIP__); if ($h -ne [IntPtr]::Zero) { return $h }; Start-Sleep -Milliseconds 250 }; [IntPtr]::Zero }
$started = @()
function Start-Client { $p = Start-Process -FilePath $exe -PassThru; $script:started += $p; $p }
function Stop-Client($p) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; [void]$p.WaitForExit(5000) }

$original = [IO.File]::ReadAllBytes($settings)
try {
  if (@(Get-Process deskmelt -ErrorAction SilentlyContinue).Count -gt 0) { throw 'a client is running: not touched' }
  Mark ("original-result " + (Pc-Result))

  foreach ($case in 'skip', 'close') {
    Reset-Settings
    Mark "$case reset-result $(Pc-Result)"
    $asked = Ask-Count
    $p = Start-Client
    $h = Wait-Page $p.Id
    Mark "$case page-came-up $($h -ne [IntPtr]::Zero) ask-log-delta $((Ask-Count) - $asked)"
    if ($h -eq [IntPtr]::Zero) { Mark "$case windows $([W]::Windows([uint32]$p.Id))"; Stop-Client $p; continue }
    Start-Sleep -Milliseconds 800
    Shot "$case-1-page"
    if ($case -eq 'skip') { [W]::ClickControl($h, __SKIP__) } else { [void][W]::PostMessage($h, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) }
    Start-Sleep -Milliseconds 1500
    Shot "$case-2-after"
    Mark "$case result-after $(Pc-Result)"
    Mark "$case skip-button-after $([W]::WithControl([uint32]$p.Id, __SKIP__) -ne [IntPtr]::Zero)"
    Mark "$case windows-after $([W]::Windows([uint32]$p.Id))"
    Stop-Client $p
    # Started again: the page does not come up.
    $asked = Ask-Count
    $p2 = Start-Client
    Start-Sleep -Seconds 6
    Mark "$case relaunch-page $([W]::WithControl([uint32]$p2.Id, __SKIP__) -ne [IntPtr]::Zero) ask-log-delta $((Ask-Count) - $asked)"
    Mark "$case relaunch-windows $([W]::Windows([uint32]$p2.Id))"
    Stop-Client $p2
  }
} catch { ($_ | Out-String) | Set-Content -Encoding utf8 "$Out\error.txt" }
finally {
  foreach ($p in $started) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
  [IO.File]::WriteAllBytes($settings, $original)
  'done' | Set-Content "$Out\done.txt"
}
'''


def settings_hash(host):
    return ps(host, r"(Get-FileHash $env:APPDATA\DeskMelt\Client\settings.json -Algorithm SHA256).Hash", check=False).strip()


def pids(host, name):
    return ps(host, f"(Get-Process {name} -ErrorAction SilentlyContinue | Sort-Object Id | ForEach-Object {{ $_.Id }}) -join ','",
              check=False).strip()


def main():
    ap = argparse.ArgumentParser()
    add_device_argument(ap, "--client-host", "windows-pc", "ssh")
    add_device_argument(ap, "--client-path", "windows-pc", "client_path")
    args = ap.parse_args()
    name = args.client_host.split("@")[-1]
    with Run(f"w90-identify-skip-{name}", date=datetime.date.today().strftime("%Y%m%d")) as t:
        clients, servers = pids(args.client_host, "deskmelt"), pids(args.client_host, "deskmelt-server")
        t.note("client/server PIDs before", f"{clients or '-'} / {servers}")
        t.check("no client is running (a running client is never stopped)", clients == "")
        if clients:
            return
        before = settings_hash(args.client_host)
        t.check("settings.json is readable", len(before) == 64)
        for stale in ("marks.txt", "error.txt", "done.txt"):
            (pathlib.Path(t.dir) / stale).unlink(missing_ok=True)
        script = SCRIPT.replace("__CLIENT__", args.client_path).replace("__SKIP__", str(SKIP_ID))
        with DesktopTask(args.client_host, script, log=t.log, time_limit_minutes=4) as task:
            task.start()
            finished = task.wait("done.txt", 150)
            t.check("desktop task finished", finished)
            if finished:
                task.fetch(t.dir)
        d = pathlib.Path(t.dir)
        if (d / "error.txt").exists():
            t.note("script error", (d / "error.txt").read_text(encoding="utf-8-sig")[:700])
            t.check("the script ran without an error", False)
        marks = (d / "marks.txt").read_text(encoding="utf-8-sig") if (d / "marks.txt").exists() else ""
        t.note("marks", marks.replace("\r", "").strip().replace("\n", " // "))

        def has(pattern):
            return re.search(pattern, marks) is not None

        for case, how in (("skip", "the Skip button"), ("close", "closing the window")):
            t.check(f"[{case}] the stored result was removed first", has(rf"{case} reset-result none"))
            t.check(f"[{case}] the page came up by itself (the Skip button, and the log line)",
                    has(rf"{case} page-came-up True ask-log-delta 1"))
            t.check(f"[{case}] {how} stores \"skipped\"", has(rf"{case} result-after skipped"))
            if case == "skip":
                t.check("[skip] the page is left (no Skip button), the settings window stays open",
                        has(r"skip skip-button-after False") and "DeskMeltSettings" in marks.split("skip windows-after")[-1].split("\n")[0]
                        if "skip windows-after" in marks else False)
            else:
                t.check("[close] the settings window is gone", has(r"close skip-button-after False")
                        and "DeskMeltSettings" not in marks.split("close windows-after")[-1].split("\n")[0])
            t.check(f"[{case}] a new start does not ask again", has(rf"{case} relaunch-page False ask-log-delta 0"))
        after = settings_hash(args.client_host)
        t.check("settings.json is back byte for byte", after == before)
        clients_after, servers_after = pids(args.client_host, "deskmelt"), pids(args.client_host, "deskmelt-server")
        t.check("no client of the check is left, the server PID is unchanged", clients_after == "" and servers_after == servers)


if __name__ == "__main__":
    main()
