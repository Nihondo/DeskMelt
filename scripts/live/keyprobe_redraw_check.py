#!/usr/bin/env python3
"""Whether the Windows Key Probe shows what is typed into it (W-113): the probe's text control held the typed text while the screen
showed an empty grey box, because WinForms painted over RichEdit (`ControlStyles.UserPaint`).

  python3 -I scripts/live/keyprobe_redraw_check.py --server windows-pc                 # the probe as it is in the repository
  python3 -I scripts/live/keyprobe_redraw_check.py --server windows-pc --variant old   # with UserPaint left on (the defect)

The probe is started in the signed-in desktop session (DesktopTask) and stopped on any exit (Ledger). A protocol client opens its
window and types 30 letters; the window's client area is captured from the screen (another DesktopTask, `CopyFromScreen`) with
the box empty and after typing, and the dark pixels are counted. Passes when the text is in the control and the typed capture
has clearly more dark pixels than the empty one (`--variant old` is expected to fail that second check).
Evidence: docs/tests/keyprobe-redraw-<server>-<variant>-<date>/ (RESULT.json, empty.png, typed.png)."""
import argparse
import json
import math
import pathlib
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[0]))
from testlib import Ledger, RawClient, Run  # noqa: E402
from testlib.keyprobe import SERVERS, SOURCES, WinKeyProbe, probe_for  # noqa: E402
from testlib.lab import device_name  # noqa: E402
from testlib.windesk import DesktopTask  # noqa: E402
from testlib import rawclient as keys  # noqa: E402

FIX_LINE = "public ProbeBox() { SetStyle(ControlStyles.UserPaint, false); }"
TYPED = "abc" * 10
# Pixels darker than this in all three channels count as text (the box is white, or grey with the defect).
DARK = 100
CAPTURE = r"""param($Out)
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class W {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
[W]::SetProcessDPIAware() | Out-Null
$h = [W]::FindWindow([NullString]::Value, '@TITLE@')
$info = @{ found = ($h -ne [IntPtr]::Zero) }
if ($h -ne [IntPtr]::Zero) {
  $r = New-Object W+RECT; [W]::GetClientRect($h, [ref]$r) | Out-Null
  $p = New-Object W+POINT; [W]::ClientToScreen($h, [ref]$p) | Out-Null
  $w = $r.R - $r.L; $hh = $r.B - $r.T
  $bmp = New-Object System.Drawing.Bitmap $w, $hh
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($p.X, $p.Y, 0, 0, $bmp.Size)
  $g.Dispose()
  $dark = 0; $sumR = 0; $sumG = 0; $sumB = 0; $n = 0
  # Skip a 4 px border (the client edge) and sample every pixel inside.
  for ($y = 4; $y -lt $hh - 4; $y++) { for ($x = 4; $x -lt $w - 4; $x++) {
    $c = $bmp.GetPixel($x, $y); $n++
    $sumR += $c.R; $sumG += $c.G; $sumB += $c.B
    if ($c.R -lt @DARK@ -and $c.G -lt @DARK@ -and $c.B -lt @DARK@) { $dark++ }
  } }
  $bmp.Save((Join-Path $Out 'shot.png'), [System.Drawing.Imaging.ImageFormat]::Png)
  $bmp.Dispose()
  $info.width = $w; $info.height = $hh; $info.dark = $dark; $info.pixels = $n
  $info.mean = @([math]::Round($sumR / $n), [math]::Round($sumG / $n), [math]::Round($sumB / $n))
  $info.foreground = ([W]::GetForegroundWindow() -eq $h)
}
($info | ConvertTo-Json -Compress) | Set-Content -Encoding UTF8 (Join-Path $Out 'shot.json')
Set-Content (Join-Path $Out 'done.txt') 'ok'
"""


def capture(host, title, directory, name, log):
    """The probe window's client area as it is on the screen now: its statistics, and the PNG saved as `<name>.png`."""
    script = CAPTURE.replace("@TITLE@", title.replace("'", "''")).replace("@DARK@", str(DARK))
    with DesktopTask(host, script, log=log) as task:
        task.start()
        if not task.wait("done.txt", 90):
            raise RuntimeError("the capture task did not finish")
        info = json.loads(task.read("shot.json").lstrip("﻿") or "{}")
        fetched = directory / f".{name}"
        task.fetch(fetched)
    shot = fetched / "shot.png"
    if shot.exists():
        shot.replace(directory / f"{name}.png")
    for leftover in fetched.iterdir():
        leftover.unlink()
    fetched.rmdir()
    return info


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", required=True, type=device_name, choices=sorted(n for n, v in SERVERS.items() if v[0] == "win"))
    ap.add_argument("--variant", choices=("current", "old"), default="current",
                    help="old: the probe without the UserPaint fix, to see the check fail")
    args = ap.parse_args()
    _kind, ssh_host, raw_host = SERVERS[args.server]
    if not (raw_host and ssh_host):
        ap.error("configure the server's address and SSH host in Config/LiveTest.local.json")
    with Run(f"keyprobe-redraw-{args.server}-{args.variant}") as t, Ledger(log=t.log) as owned:
        t.phase("the probe")
        probe = probe_for(args.server, time.strftime("%H%M%S"), ledger=owned, log=t.log)
        source = (SOURCES / "KeyProbe.cs").read_text(encoding="utf-8")
        t.check("the repository's probe has the UserPaint fix", FIX_LINE in source)
        if args.variant == "old":
            # The same launcher and title, with the fix taken out of the source.
            assert isinstance(probe, WinKeyProbe)
            launcher = (SOURCES / "keyprobe_win.ps1").read_text(encoding="utf-8")
            script = (launcher.replace("@SOURCE@", source.replace(FIX_LINE, "")).replace("@TITLE@", probe.title)
                      .replace("@DEADLINE@", "900").replace("@LAYOUT@", "ja-JP"))
            probe.task = DesktopTask(probe.host, script, log=t.log, time_limit_minutes=math.ceil(900 / 60) + 2)
        ready = probe.start()
        t.check("the probe is up", True, f"window {ready.get('windowNumber')}")
        raw = RawClient(raw_host, name="keyprobe-redraw")
        owned.add("protocol connection", raw.close)
        t.phase("open and type")
        opened = raw.open_window(probe.title, timeout=30)
        t.check("a stream opens on the probe window", opened is not None, probe.title)
        if opened is None:
            return
        stream, _window = opened
        probe.clear()
        probe.settle()
        empty = capture(ssh_host, probe.title, t.dir, "empty", t.log)
        t.note("empty", empty)
        t.check("the empty box was captured in front", empty.get("found") is True and empty.get("foreground") is True, json.dumps(empty))
        for letter in TYPED:
            raw.tap(stream, {"a": keys.KEY_A, "b": keys.KEY_B, "c": keys.KEY_C}[letter])
        probe.settle()
        t.check("the control holds the typed text", probe.text() == TYPED, f"got {probe.text()!r}")
        time.sleep(0.5)
        typed = capture(ssh_host, probe.title, t.dir, "typed", t.log)
        t.note("typed", typed)
        t.check("the typed box was captured in front", typed.get("found") is True and typed.get("foreground") is True, json.dumps(typed))
        grown = typed.get("dark", 0) - empty.get("dark", 0)
        t.check("the typed text shows on the screen (dark pixels grew by at least 100)", grown >= 100,
                f"dark {empty.get('dark')} -> {typed.get('dark')}, mean colour {empty.get('mean')} -> {typed.get('mean')}")
    # `Run` records an exception as a failed check and swallows it, and an early return leaves the checks so far: the exit
    # code says whether every check passed and everything this run made was cleaned up (review of W-113).
    sys.exit(1 if t.failed or owned.errors else 0)


if __name__ == "__main__":
    main()
