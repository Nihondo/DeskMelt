#!/usr/bin/env python3
"""G-56 (Windows client): the console-less client's command line, in the signed-in desktop of a Windows host.

  python3 -I scripts/live/g56_windows_client_cli_check.py [--client-host operator@windows-pc] [--server mac-vm.example]
                                                           [--probe-server mac-vm | --open <text of an existing window>]

Checks, each in a console the desktop task opens itself (a visible `cmd` window for a few seconds):
  (2) `deskmelt.exe --help` run from a terminal shows the usage in that terminal (read back from the console's
      screen buffer: the client has no console of its own and joins its parent's);
  (3) `deskmelt.exe --bogus 2> err.txt` puts the error into the file and nothing on the screen;
  (4) a second interactive start hands over to the running client (it exits within seconds, the running client keeps its PID);
  (5) automation (`--host ... --open ... --exit-after N`) opens a window and ends itself after about N seconds with exit 0;
      and the client decodes it (W-121, TEST-EXPANSION 4c): the part of the client's `client.log` written during (5) has the
      `opening … — <title>` line, the stream it opened, a decoder, a first picture, `fps` lines (frames kept coming) and no
      decode or draw error. The window is a Key Probe this check starts on `--probe-server` (stopped at the end) while a
      protocol client (RawClient) types into it, so the picture keeps changing; `--open` uses an existing window instead and
      then only the first picture is required. The log has no process IDs: the running client is idle meanwhile, and the
      lines are taken from the automation's `opening` line on.
The pairing code comes from this Mac's Keychain into the task's temporary script and is never printed.
It needs a client already running for (4); a running client and server are never stopped. (4) makes that client show its main window.
Evidence: docs/tests/g56-windows-client-cli-<host>-<date>/.
"""
import argparse
import datetime
import pathlib
import re
import subprocess
import sys
import threading
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
from testlib import DesktopTask, Run, exit_with, ps
from testlib import Ledger, RawClient  # noqa: E402
from testlib.keyprobe import SERVERS, probe_for  # noqa: E402
from testlib.lab import add_device_argument, device_name  # noqa: E402
from testlib.rawclient import KEY_A, KEY_B, KEY_C  # noqa: E402

KEYCHAIN_SERVICE = "com.dmng.deskmelt.DeskMeltClient.pairingCode"
EXIT_AFTER = 20

SCRIPT = r"""param($Out)
$ErrorActionPreference = 'Stop'
trap { ($_ | Out-String) | Set-Content -Encoding utf8 "$Out\error.txt"; 'done' | Set-Content "$Out\done.txt"; break }
$env:DESKMELT_PAIRING_CODE = '__CODE__'
$exe = '__CLIENT__'
function Mark($line) { $line | Add-Content -Encoding utf8 "$Out\marks.txt" }
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices; using System.Collections.Generic;
public static class C {
  [StructLayout(LayoutKind.Sequential)] public struct COORD { public short X, Y; }
  [StructLayout(LayoutKind.Sequential)] public struct SMALL_RECT { public short L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct CSBI { public COORD Size, Cursor; public ushort Attr; public SMALL_RECT Window; public COORD Max; }
  [DllImport("kernel32.dll")] static extern bool FreeConsole();
  [DllImport("kernel32.dll")] static extern bool AttachConsole(uint pid);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern IntPtr CreateFile(string n, uint a, uint s, IntPtr sa, uint d, uint f, IntPtr t);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll")] static extern bool GetConsoleScreenBufferInfo(IntPtr h, out CSBI i);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool ReadConsoleOutputCharacter(IntPtr h, StringBuilder s, uint len, COORD c, out uint read);
  // The text on the screen of the console that process `pid` owns.
  public static string Screen(uint pid) {
    FreeConsole();
    if (!AttachConsole(pid)) return "ATTACH-FAILED";
    try {
      IntPtr h = CreateFile("CONOUT$", 0xC0000000, 3, IntPtr.Zero, 3, 0, IntPtr.Zero);
      CSBI i; GetConsoleScreenBufferInfo(h, out i);
      var all = new StringBuilder();
      for (short y = 0; y <= i.Cursor.Y; y++) {
        var row = new StringBuilder(i.Size.X + 1); uint n; COORD c; c.X = 0; c.Y = y;
        ReadConsoleOutputCharacter(h, row, (uint)i.Size.X, c, out n);
        all.AppendLine(row.ToString().TrimEnd());
      }
      CloseHandle(h);
      return all.ToString();
    } finally { FreeConsole(); }
  }
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  public static int VisibleWindows(uint pid) {
    int n = 0;
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid && IsWindowVisible(h)) n++; return true; }, IntPtr.Zero);
    return n;
  }
  public static uint ForegroundPid() { uint p; GetWindowThreadProcessId(GetForegroundWindow(), out p); return p; }
}
"@

# Runs a batch file in a console window of its own (a visible cmd), reads that console's screen after a pause, closes it.
function InTerminal($name, $body) {
  $bat = "$Out\$name.cmd"
  Set-Content -Encoding ascii $bat ("@echo off`r`n" + $body + "`r`nping -n 12 127.0.0.1 >nul`r`n")
  $cmd = Start-Process cmd.exe -ArgumentList '/c', "`"$bat`"" -PassThru
  Start-Sleep 4
  $screen = [C]::Screen([uint32]$cmd.Id)
  Stop-Process -Id $cmd.Id -Force -ErrorAction SilentlyContinue
  $screen | Set-Content -Encoding utf8 "$Out\$name-screen.txt"
}

InTerminal 'help' "`"$exe`" --help"
InTerminal 'bogus' "`"$exe`" --bogus 2> `"$Out\bogus-err.txt`""
Start-Sleep 1

# (4) a second interactive start while a client runs
$running = @(Get-Process deskmelt -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe })
Mark ("running-before " + (($running | ForEach-Object { $_.Id }) -join ','))
$watch = [Diagnostics.Stopwatch]::StartNew()
$second = Start-Process -FilePath $exe -PassThru
$exited = $second.WaitForExit(10000)
Mark ("second-exited $exited after-ms $($watch.ElapsedMilliseconds)")
if (-not $exited) { Stop-Process -Id $second.Id -Force }
Start-Sleep 1
Mark ("running-after " + ((@(Get-Process deskmelt -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) | ForEach-Object { $_.Id }) -join ','))
$front = [C]::ForegroundPid()
Mark ("foreground-pid $front is-running-client " + (($running | ForEach-Object { $_.Id }) -contains [int]$front))

# (5) automation; the part of client.log written meanwhile is kept (both clients append to it)
$log = Join-Path $env:LOCALAPPDATA 'DeskMelt\Client\client.log'
$logStart = if (Test-Path $log) { (Get-Item $log).Length } else { 0 }
$run = Start-Process -FilePath $exe -ArgumentList '--host','__HOST__','--open','__OPEN__','--exit-after','__EXIT__' -PassThru
$windows = 0
for ($i = 0; $i -lt 40 -and $windows -eq 0; $i++) { Start-Sleep -Milliseconds 500; $windows = [C]::VisibleWindows([uint32]$run.Id) }
Mark "automation-windows $windows"
$ended = $run.WaitForExit(60000)
if (-not $ended) { Stop-Process -Id $run.Id -Force }
Mark ("automation-ended $ended exit $($run.ExitCode) seconds " + [math]::Round(($run.ExitTime - $run.StartTime).TotalSeconds, 1))
if (Test-Path $log) {
  $stream = [IO.File]::Open($log, 'Open', 'Read', 'ReadWrite')
  [void]$stream.Seek($logStart, 'Begin')
  $reader = New-Object IO.StreamReader($stream, [Text.Encoding]::UTF8)
  $reader.ReadToEnd() | Set-Content -Encoding utf8 "$Out\client-log.txt"
  $reader.Close()
}
'done' | Set-Content "$Out\done.txt"
"""


def opens(line, wanted):
    """Whether `line` is the client's `opening <app> — <title>` line for `--open wanted`: the app's name or the window's title
    contains it, case ignored, as `App::open_requested_window` chooses (review 2b84075..88e8c73, Codex R9)."""
    m = re.search(r" opening (.*?) — (.*)$", line.rstrip())
    return bool(m) and any(wanted.lower() in part.lower() for part in m.groups())


def decode_report(log_text, title):
    """What the client's log says about the window it opened for `title` (W-121): None without the `opening … — …` line of a
    window that `--open title` matches, else {stream, decoder, firstPicture (w, h, window w, window h) or None, fps [..], errors
    [..], keyRequests, gaps}. Only the lines from that `opening` line on count, and of them only the ones of the stream it opened."""
    lines = log_text.splitlines()
    start = next((i for i, line in enumerate(lines) if opens(line, title)), None)
    if start is None:
        return None
    later = lines[start:]
    opened = next((m for m in (re.search(r"opened for stream (\d+)", line) for line in later) if m), None)
    report = {"stream": None, "decoder": None, "firstPicture": None, "fps": [], "errors": [], "keyRequests": 0, "gaps": 0}
    if not opened:
        return report
    stream = report["stream"] = int(opened.group(1))
    for line in later:
        if not re.search(rf"\bstream {stream}\b", line):
            continue
        if m := re.search(rf"stream {stream}: decoder (.+)$", line):
            report["decoder"] = report["decoder"] or m.group(1).strip()
        elif m := re.search(rf"stream {stream}: first picture (\d+)x(\d+), window (\d+)x(\d+)", line):
            report["firstPicture"] = report["firstPicture"] or tuple(map(int, m.groups()))
        elif m := re.search(rf"stream {stream}: ([\d.]+) fps", line):
            report["fps"].append(float(m.group(1)))
        elif "asks for a key frame" in line:
            report["keyRequests"] += 1
        elif "sequence gap" in line:
            report["gaps"] += 1
        elif re.search(r"cannot decode|cannot draw|no decoder for|cannot resize", line):
            report["errors"].append(line.strip()[:200])
    return report


def check_decode(t, report, title, needs_fps):
    t.note("(5) decode", report)
    if not t.check("(5) the client's log has the window it opened", report is not None, title):
        return
    t.check("(5) a stream was opened for it", report["stream"] is not None)
    t.check("(5) a decoder was chosen", bool(report["decoder"]), report["decoder"])
    first = report["firstPicture"]
    t.check("(5) a first picture was drawn", bool(first) and first[0] > 0 and first[1] > 0, first)
    if needs_fps:
        t.check("(5) frames kept coming", any(fps > 0 for fps in report["fps"]), report["fps"][:8])
    t.check("(5) no decode or draw error", not report["errors"], report["errors"][:3])


def type_while(raw, stream, stop):
    """Types a letter every half second into the window until `stop` is set, so that the picture keeps changing."""
    letters = [KEY_A, KEY_B, KEY_C]
    i = 0
    while not stop.wait(0.5):
        raw.tap(stream, letters[i % len(letters)])
        i += 1


def pairing_code(host_port):
    p = subprocess.run(["security", "find-generic-password", "-s", KEYCHAIN_SERVICE, "-a", host_port, "-w"],
                       capture_output=True, text=True)
    code = p.stdout.strip()
    return code if p.returncode == 0 and re.fullmatch(r"[A-Za-z0-9-]+", code) else None


def pids(host, name):
    out = ps(host, f"(Get-Process {name} -ErrorAction SilentlyContinue | Sort-Object Id | ForEach-Object {{ $_.Id }}) -join ','",
             check=False)
    return out.strip()


def main():
    ap = argparse.ArgumentParser()
    add_device_argument(ap, "--client-host", "windows-pc", "ssh")
    add_device_argument(ap, "--client-path", "windows-pc", "client_path")
    add_device_argument(ap, "--server", "mac-vm", "address")
    ap.add_argument("--port", type=int, default=47800)
    ap.add_argument("--probe-server", default=device_name("mac-vm"), type=device_name,
                    help="the configured server --server points at, where the Key Probe window is started (default mac-vm)")
    ap.add_argument("--open", help="open this existing window (text of its app name or title) instead of a Key Probe")
    args = ap.parse_args()
    name = args.client_host.split("@")[-1]
    with Run(f"g56-windows-client-cli-{name}", date=datetime.date.today().strftime("%Y%m%d")) as t, Ledger(log=t.log) as owned:
        stop_typing = threading.Event()
        if args.open:
            title = args.open
        else:
            if args.probe_server not in SERVERS:
                t.check("the probe server is configured", False, args.probe_server)
                return
            probe = probe_for(args.probe_server, f"g56{time.strftime('%H%M%S')}", ledger=owned, log=t.log)
            probe.start()
            title = probe.title
            raw = RawClient(args.server, port=args.port, name="g56-typing")
            owned.add("protocol connection", raw.close)
            opened = raw.open_window(title, timeout=30)
            if not t.check("the Key Probe window is listed", opened is not None, title):
                return
            typing = threading.Thread(target=type_while, args=(raw, opened[0], stop_typing), daemon=True)
            typing.start()
            # Registered after the connection, so it is undone first: the typing stops before the connection closes.
            owned.add("stop typing", lambda: (stop_typing.set(), typing.join(5)))
        code = pairing_code(f"{args.server}:{args.port}")
        t.check("pairing code readable from the Keychain", code is not None)
        if code is None:
            return
        for stale in ("marks.txt", "error.txt", "done.txt", "client-log.txt"):
            (pathlib.Path(t.dir) / stale).unlink(missing_ok=True)
        clients_before, servers_before = pids(args.client_host, "deskmelt"), pids(args.client_host, "deskmelt-server")
        t.note("client/server PIDs before", f"{clients_before} / {servers_before}")
        t.check("a client is running (needed for the hand-over check)", bool(clients_before))
        # The values go into single-quoted PowerShell strings: a quote in them is doubled (agy R12).
        quoted = lambda value: str(value).replace("'", "''")  # noqa: E731
        script = (SCRIPT.replace("__CODE__", quoted(code)).replace("__CLIENT__", quoted(args.client_path))
                  .replace("__HOST__", quoted(args.server)).replace("__OPEN__", quoted(title)).replace("__EXIT__", str(EXIT_AFTER)))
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
            return

        def read(file):
            p = d / file
            return p.read_text(encoding="utf-8-sig") if p.exists() else ""

        help_screen, bogus_screen, bogus_err = read("help-screen.txt"), read("bogus-screen.txt"), read("bogus-err.txt")
        t.check("(2) --help shows the usage in the terminal", "deskmelt --host" in help_screen and "--launch-app" in help_screen)
        t.check("(3) 2> err.txt: the error is in the file", "unknown argument --bogus" in bogus_err)
        t.check("(3) 2> err.txt: nothing of it on the screen", "unknown argument" not in bogus_screen)
        marks = read("marks.txt")
        t.note("marks", marks.replace("\r", "").strip().replace("\n", " // "))
        m = re.search(r"second-exited (\w+) after-ms (\d+)", marks)
        t.check("(4) a second start exits by itself within 8 s", bool(m) and m.group(1) == "True" and int(m.group(2)) < 8000)
        before = re.search(r"running-before (\S*)", marks)
        after = re.search(r"running-after (\S*)", marks)
        t.check("(4) the running client keeps its PID", bool(before and after and before.group(1) and before.group(1) == after.group(1)))
        t.check("(4) the running client's window is in front", "is-running-client True" in marks)
        t.check("(5) automation opened a window", re.search(r"automation-windows [1-9]", marks) is not None)
        e = re.search(r"automation-ended (\w+) exit (-?\d+) seconds ([\d.]+)", marks)
        t.check("(5) automation ended by itself with exit 0 after about --exit-after",
                bool(e) and e.group(1) == "True" and e.group(2) == "0" and EXIT_AFTER - 3 <= float(e.group(3)) <= EXIT_AFTER + 10)
        check_decode(t, decode_report(read("client-log.txt"), title), title, needs_fps=not args.open)
        clients_after, servers_after = pids(args.client_host, "deskmelt"), pids(args.client_host, "deskmelt-server")
        t.check("the original client and server PIDs are still there",
                set(clients_before.split(",")) <= set(clients_after.split(",")) and servers_before == servers_after)


if __name__ == "__main__":
    exit_with(main)
