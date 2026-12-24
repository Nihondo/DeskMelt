#!/usr/bin/env python3
"""W-51: the Windows server's settings window (size, vertical scroll, spacing) at the host's current display scale.

Runs in the signed-in desktop session of a Windows host (default windows-vm, a VM): opens the installed server's settings
window from its notification-area icon (UI Automation finds the icon and the panel's "Settings…" button; the clicks are real
mouse clicks), and for each of the five pages measures the window (`GetWindowRect`/`GetClientRect`, the vertical scroll
range, the position after "scroll to the bottom"). Then it makes the window much shorter and measures the Security page
again, takes a picture of the window on every page, and closes the window. It refuses to run when a settings window is
already open (it would be the user's) and closes only the window it opened.

  python3 -I scripts/live/w51_settings_check.py [--host operator@windows-vm]

What must hold at any scale: the window lies inside the work area; every page can be scrolled to its end; where the page's
content fits the window there is no scroll bar; a window made much shorter gets a scroll bar that reaches the last line.
Change the scale with the display's `DisplayConfigSetDeviceInfo` helper, run this again, then restore the original scale.
Evidence: docs/tests/w51-settings-<host>-dpi<DPI>-<date>/.
"""
import argparse
import datetime
import json
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
from testlib import DesktopTask, Run  # noqa: E402
from testlib.lab import add_device_argument  # noqa: E402

MEASURE_BODY = r'''  $names = 'general', 'security', 'video', 'network', 'permissions'
  $pages = @()
  for ($i = 0; $i -lt 5; $i++) {
    Select-Page $i
    $pages += Measure-Window $names[$i] $true
    Shot ("page-" + $names[$i])
  }
  # Much shorter: 420 px at 96 DPI (scaled), the width as it is.
  $dpi = [Dm]::GetDpiForWindow($h)
  $current = New-Object Dm+RECT; [void][Dm]::GetWindowRect($h, [ref]$current)
  [void][Dm]::SetWindowPos($h, [IntPtr]::Zero, 40, 10, ($current.R - $current.L), [int](420 * $dpi / 96), 0x0004)
  Start-Sleep -Milliseconds 900
  Select-Page 1
  $short = Measure-Window 'security-short' $true
  Shot 'security-short'
  [void][Dm]::SendMessage($h, 0x115, [IntPtr]7, [IntPtr]::Zero); Start-Sleep -Milliseconds 500
  Shot 'security-short-bottom'
  $result = [ordered]@{ dpi = $dpi; workArea = @($wa.X, $wa.Y, $wa.Width, $wa.Height); pages = $pages; short = $short }
  $result | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 "$Out\result.json"
'''

TAB_BODY = r'''  # Much shorter, on the Security page; then Tab step by step (keybd_event, as a keyboard does). After each step the control
  # that has the focus must lie inside the visible part of the window: the scroll follows the focus (about 150 ms later).
  $dpi = [Dm]::GetDpiForWindow($h)
  $current = New-Object Dm+RECT; [void][Dm]::GetWindowRect($h, [ref]$current)
  [void][Dm]::SetWindowPos($h, [IntPtr]::Zero, 40, 10, ($current.R - $current.L), [int](420 * $dpi / 96), 0x0004)
  Start-Sleep -Milliseconds 900
  Select-Page 1
  [uint32]$processId = 0; $threadId = [Dm]::GetWindowThreadProcessId($h, [ref]$processId)
  function Focused { $g = New-Object Dm+GUITHREADINFO; $g.cbSize = [Runtime.InteropServices.Marshal]::SizeOf($g); [void][Dm]::GetGUIThreadInfo($threadId, [ref]$g); $g.focus }
  # Start from the list of pages: Tab until the focus is on it.
  for ($k = 0; $k -lt 6 -and -not ([Dm]::Describe((Focused))).StartsWith('ListBox'); $k++) { [Dm]::Tab(); Start-Sleep -Milliseconds 400 }
  $rows = @()
  for ($i = 0; $i -lt 16; $i++) {
    [Dm]::Tab(); Start-Sleep -Milliseconds 700
    $focus = Focused
    $c = New-Object Dm+RECT; [void][Dm]::GetClientRect($h, [ref]$c)
    $origin = New-Object Dm+POINT; [void][Dm]::ClientToScreen($h, [ref]$origin)
    $fr = New-Object Dm+RECT; [void][Dm]::GetWindowRect($focus, [ref]$fr)
    $si = New-Object Dm+SCROLLINFO; $si.cbSize = 28; $si.fMask = 0x17; [void][Dm]::GetScrollInfo($h, 1, [ref]$si)
    $top = $fr.T - $origin.Y; $bottom = $fr.B - $origin.Y
    $rows += [pscustomobject]@{ step = $i + 1; focus = [Dm]::Describe($focus); top = $top; bottom = $bottom; clientHeight = $c.B
                                visible = (($top -ge 0) -and ($bottom -le $c.B)); scrollPos = $si.nPos; scrollMax = $si.nMax }
  }
  Shot 'tab-end'
  [pscustomobject]@{ dpi = $dpi; rows = $rows } | ConvertTo-Json -Depth 4 | Set-Content -Encoding utf8 "$Out\tab.json"
'''

SCRIPT = r'''param($Out)
$ErrorActionPreference = 'Stop'
trap { ($_ | Out-String) | Set-Content -Encoding utf8 "$Out\error.txt"; 'done' | Set-Content "$Out\done.txt"; break }
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Windows.Forms,System.Drawing
Add-Type -TypeDefinition @"
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public class Dm {
  public struct RECT { public int L, T, R, B; }
  public struct SCROLLINFO { public uint cbSize, fMask; public int nMin, nMax; public uint nPage; public int nPos, nTrackPos; }
  public delegate bool EnumChild(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int cx, int cy, uint f);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern int GetScrollInfo(IntPtr h, int bar, ref SCROLLINFO i);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr h, EnumChild p, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern int GetDlgCtrlID(IntPtr h);
  public struct POINT { public int X, Y; }
  public struct GUITHREADINFO { public int cbSize, flags; public IntPtr active, focus, capture, menu, move, caret; public RECT caretRect; }
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] public static extern bool GetGUIThreadInfo(uint t, ref GUITHREADINFO i);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern void keybd_event(byte v, byte s, uint f, UIntPtr e);
  public static void Tab() { keybd_event(0x09, 0, 0, UIntPtr.Zero); keybd_event(0x09, 0, 2, UIntPtr.Zero); }
  public static string Describe(IntPtr w) { var c = new StringBuilder(64); GetClassName(w, c, 64); var t = new StringBuilder(128); GetWindowText(w, t, 128); return c + "|" + t; }
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
  public static IntPtr FirstChildOfClass(IntPtr parent, string cls) {
    IntPtr found = IntPtr.Zero;
    EnumChildWindows(parent, (h, l) => { var s = new StringBuilder(64); GetClassName(h, s, 64); if (s.ToString() == cls) { found = h; return false; } return true; }, IntPtr.Zero);
    return found;
  }
  public static void Click(int x, int y) { SetCursorPos(x, y); System.Threading.Thread.Sleep(150); mouse_event(2, 0, 0, 0, UIntPtr.Zero); mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
}
"@
[void][Dm]::SetProcessDPIAware()
$root = [System.Windows.Automation.AutomationElement]::RootElement
function Visible-Named($names) {
  # UI Automation elements of the desktop whose name is one of $names (or starts with it) and that are on screen.
  $all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
  foreach ($e in $all) { try {
    $n = $e.Current.Name
    if ($n -and -not $e.Current.IsOffscreen) { foreach ($want in $names) { if ($n -eq $want -or $n.StartsWith($want)) { $e } } }
  } catch {} }
}
function Click-Element($e) { $r = $e.Current.BoundingRectangle; [Dm]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2)) }
function Wait-Window($seconds) { for ($i = 0; $i -lt ($seconds * 4); $i++) { $h = [Dm]::FindWindow('DeskMeltSettings', $null); if ($h -ne [IntPtr]::Zero) { return $h }; Start-Sleep -Milliseconds 250 }; [IntPtr]::Zero }

if ([Dm]::FindWindow('DeskMeltSettings', $null) -ne [IntPtr]::Zero) { throw 'a settings window is already open: not touched' }

# 1. The tray icon: in the notification area, or behind the "show hidden icons" chevron.
$icon = @(Visible-Named @('DeskMelt Server')) | Select-Object -First 1
if (-not $icon) {
  $chevron = @(Visible-Named @('非表示のアイコンを表示する', 'Show hidden icons')) | Select-Object -First 1
  if ($chevron) { Click-Element $chevron; Start-Sleep -Milliseconds 1200; $icon = @(Visible-Named @('DeskMelt Server')) | Select-Object -First 1 }
}
if (-not $icon) { throw 'the DeskMelt Server tray icon was not found' }
Click-Element $icon
Start-Sleep -Milliseconds 1500
# 2. The panel's Settings button.
$button = @(Visible-Named @('設定…', '設定...', 'Settings…', 'Settings...')) | Select-Object -First 1
if (-not $button) { throw 'the panel has no Settings button (is the panel open?)' }
Click-Element $button
$h = Wait-Window 6
if ($h -eq [IntPtr]::Zero) { throw 'the settings window did not open' }
try {
  [void][Dm]::SetForegroundWindow($h)
  Start-Sleep -Milliseconds 800
  $list = [Dm]::FirstChildOfClass($h, 'ListBox')
  $listId = [Dm]::GetDlgCtrlID($list)
  $wa = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
  function Measure-Window($name, $bottom) {
    $r = New-Object Dm+RECT; $c = New-Object Dm+RECT
    [void][Dm]::GetWindowRect($h, [ref]$r); [void][Dm]::GetClientRect($h, [ref]$c)
    $si = New-Object Dm+SCROLLINFO; $si.cbSize = 28; $si.fMask = 0x17
    $ok = [Dm]::GetScrollInfo($h, 1, [ref]$si)
    $o = [ordered]@{ name = $name; left = $r.L; top = $r.T; width = ($r.R - $r.L); height = ($r.B - $r.T); clientWidth = $c.R; clientHeight = $c.B
                     scrollOk = $ok; min = $si.nMin; max = $si.nMax; page = $si.nPage; pos = $si.nPos }
    if ($bottom) {
      [void][Dm]::SendMessage($h, 0x115, [IntPtr]7, [IntPtr]::Zero); Start-Sleep -Milliseconds 500   # WM_VSCROLL, SB_BOTTOM
      $si2 = New-Object Dm+SCROLLINFO; $si2.cbSize = 28; $si2.fMask = 0x17
      [void][Dm]::GetScrollInfo($h, 1, [ref]$si2); $o.bottomPos = $si2.nPos
      [void][Dm]::SendMessage($h, 0x115, [IntPtr]6, [IntPtr]::Zero); Start-Sleep -Milliseconds 300   # SB_TOP
    }
    [pscustomobject]$o
  }
  function Select-Page($index) {
    [void][Dm]::SendMessage($list, 0x186, [IntPtr]$index, [IntPtr]::Zero)                          # LB_SETCURSEL
    $wparam = [IntPtr](($listId -band 0xFFFF) -bor (1 -shl 16))                                     # LBN_SELCHANGE
    [void][Dm]::SendMessage($h, 0x111, $wparam, $list)                                              # WM_COMMAND
    Start-Sleep -Milliseconds 700
  }
  function Shot($name) {
    $r = New-Object Dm+RECT; [void][Dm]::GetWindowRect($h, [ref]$r)
    $bmp = New-Object System.Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
    $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size); $g.Dispose()
    $bmp.Save((Join-Path $Out "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
  }
__BODY__
} finally {
  # Only the window this script opened.
  [void][Dm]::PostMessage($h, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
}
Start-Sleep -Milliseconds 800
'closed: ' + ([Dm]::FindWindow('DeskMeltSettings', $null) -eq [IntPtr]::Zero) | Set-Content "$Out\closed.txt"
'done' | Set-Content "$Out\done.txt"
'''


def main():
    ap = argparse.ArgumentParser()
    add_device_argument(ap, "--host", "windows-vm", "ssh")
    ap.add_argument("--tab", action="store_true", help="instead of measuring: shrink the window and press Tab through the Security page")
    args = ap.parse_args()
    name = args.host.split("@")[-1]
    stamp = datetime.date.today().strftime("%Y%m%d")
    with Run(f"w51-{'tab' if args.tab else 'settings'}-{name}", date=stamp) as t:
        for stale in ("result.json", "tab.json", "error.txt", "closed.txt", "done.txt"):
            (pathlib.Path(t.dir) / stale).unlink(missing_ok=True)
        script = SCRIPT.replace("__BODY__", TAB_BODY if args.tab else MEASURE_BODY)
        with DesktopTask(args.host, script, log=t.log, time_limit_minutes=3) as task:
            task.start()
            finished = task.wait("done.txt", 120)
            t.check("desktop task finished", finished)
            if finished:
                task.fetch(t.dir)
        out = pathlib.Path(t.dir)
        if (out / "error.txt").exists():
            t.note("script error", (out / "error.txt").read_text(encoding="utf-8-sig")[:600])
            t.check("the script ran without an error", False)
            return
        if args.tab:
            if not (out / "tab.json").exists():
                t.check("tab result written", False)
                return
            tab = json.loads((out / "tab.json").read_text(encoding="utf-8-sig"))
            rows = tab["rows"] if isinstance(tab["rows"], list) else [tab["rows"]]
            t.note("dpi", tab["dpi"])
            for row in rows:
                t.note(f"step {row['step']}", f"{row['focus']} top={row['top']} bottom={row['bottom']} client={row['clientHeight']} "
                                              f"visible={row['visible']} scroll={row['scrollPos']}/{row['scrollMax']}")
            t.check("16 Tab steps were taken", len(rows) == 16)
            t.check("every control that got the focus is inside the visible part of the window", all(row["visible"] for row in rows))
            t.check("the scroll moved (the focus went to controls below the first screen)", any(row["scrollPos"] > 0 for row in rows))
            t.check("the window opened by the check is closed", (out / "closed.txt").read_text(encoding="utf-8-sig").strip().endswith("True"))
            return
        if not (out / "result.json").exists():
            t.check("result written", False)
            return
        result = json.loads((out / "result.json").read_text(encoding="utf-8-sig"))
        dpi, (wx, wy, ww, wh) = result["dpi"], result["workArea"]
        t.note("dpi / work area", f"{dpi} / {ww}x{wh}")
        # The same folder for every scale would overwrite itself: say which scale this was.
        (out / f"dpi-{dpi}.txt").write_text(f"{dpi}\n", encoding="utf-8")
        for page in result["pages"]:
            needs_scroll = page["max"] - page["min"] + 1 > page["page"]
            inside = page["left"] >= wx and page["top"] >= wy and page["left"] + page["width"] <= wx + ww and page["top"] + page["height"] <= wy + wh
            reaches_end = (not needs_scroll) or page["bottomPos"] + page["page"] > page["max"]
            t.note(f"page {page['name']}", f"window {page['width']}x{page['height']} client {page['clientWidth']}x{page['clientHeight']} "
                                         f"scroll min={page['min']} max={page['max']} page={page['page']} bottomPos={page.get('bottomPos')}")
            t.check(f"{page['name']}: window inside the work area", inside)
            t.check(f"{page['name']}: scrolls to its last line", reaches_end)
        short = result["short"]
        short_needs_scroll = short["max"] - short["min"] + 1 > short["page"]
        t.note("short window", f"{short['width']}x{short['height']} client {short['clientWidth']}x{short['clientHeight']} "
                               f"scroll min={short['min']} max={short['max']} page={short['page']} bottomPos={short.get('bottomPos')}")
        t.check("a much shorter window has a scroll bar", short_needs_scroll)
        t.check("and it reaches the last line", short_needs_scroll and short["bottomPos"] + short["page"] > short["max"])
        t.check("the window opened by the check is closed", (out / "closed.txt").read_text(encoding="utf-8-sig").strip().endswith("True"))


if __name__ == "__main__":
    main()
