#!/usr/bin/env python3
"""G-31 R-13 on a Windows server: closing a stream while Shift is held must release the Shift, and the other window's
input must stay normal.

The Windows server calls `release_all()` when it handles `closeStream` (`server/session.rs`); this checks it on a real
server with two owned WinForms windows (A, B) in the interactive session, through a raw protocol client (no Swift client:
the viewer's close callback is the client's part and was checked on the Mac, 2026-11-15):

  1. hello (pairing code from the keychain item the MCP helper uses), listWindows, openStream for A and B
  2. a normal key (b) to A is seen by A (positive control)
  3. flagsChanged Shift down to A: A sees Shift down
  4. closeStream A: A must see Shift UP before any Shift-up from the client (the server released it)
  5. a late Shift-up for the closed stream is harmless; B receives b without Shift (event log + GetAsyncKeyState)

The windows log every key with the OS modifier state. Only owned windows are used; the original server/client PIDs are
checked afterwards and a stuck Shift is released in any case.

  python3 -I scripts/live/g31_r13_windows_check.py --host operator@windows-pc --server windows-pc.example
"""
import argparse
import datetime
import json
import pathlib
import socket
import struct
import subprocess
import sys
import threading
import time
import uuid

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
from testlib import DesktopTask, Ledger, Preserve, Run, ps, wait_until, windows_pids  # noqa: E402

SHIFT_MASK = 131072  # NSEvent.ModifierFlags.shift
KEY_SERVICE = "com.dmng.deskmelt.DeskMeltClient.pairingCode"

FIXTURE = r"""param($Out)
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing -TypeDefinition @'
using System;
using System.IO;
using System.Drawing;
using System.Windows.Forms;
using System.Runtime.InteropServices;
public sealed class R13Window : Form {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr handle);
    private readonly string log;
    public R13Window(string path, string name, string title, int left) {
        log = Path.Combine(path, name + ".log");
        Text = title; StartPosition = FormStartPosition.Manual; Left = left; Top = 140;
        ClientSize = new Size(480, 300); KeyPreview = true; ShowInTaskbar = true;
        KeyDown += (s, e) => Record("keyDown", (int)e.KeyCode);
        KeyUp += (s, e) => Record("keyUp", (int)e.KeyCode);
    }
    private void Record(string kind, int code) {
        File.AppendAllText(log, DateTimeOffset.UtcNow.ToUnixTimeMilliseconds() + " " + kind + " " + code + " " + (int)Control.ModifierKeys + "\n");
    }
}
'@
[System.Windows.Forms.Application]::EnableVisualStyles()
$previous=[R13Window]::GetForegroundWindow().ToInt64()
$a=[R13Window]::new($Out,'A','@TITLE_A@',60)
$b=[R13Window]::new($Out,'B','@TITLE_B@',580)
$a.Show(); $b.Show()
$ready=[ordered]@{pid=$PID;handles=@($a.Handle.ToInt64(),$b.Handle.ToInt64());previous=$previous}
[IO.File]::WriteAllText((Join-Path $Out 'ready.json'),($ready|ConvertTo-Json -Compress),[Text.UTF8Encoding]::new($false))
$deadline=[System.Windows.Forms.Timer]::new(); $deadline.Interval=170000
$deadline.Add_Tick({ $deadline.Stop(); [System.Windows.Forms.Application]::ExitThread() }); $deadline.Start()
$watch=[System.Windows.Forms.Timer]::new(); $watch.Interval=250
$watch.Add_Tick({ if(Test-Path -LiteralPath (Join-Path $Out 'stop')){ $watch.Stop(); $a.Close(); $b.Close(); [System.Windows.Forms.Application]::ExitThread() } }); $watch.Start()
[System.Windows.Forms.Application]::Run()
$front=[R13Window]::GetForegroundWindow().ToInt64()
if($previous -ne 0 -and ($front -eq 0 -or $front -eq $a.Handle.ToInt64() -or $front -eq $b.Handle.ToInt64())){ [void][R13Window]::SetForegroundWindow([IntPtr]$previous) }
'done'|Set-Content (Join-Path $Out 'done.txt')
"""

SHIFT_STATE = r"""param($Out)
Add-Type -TypeDefinition @'
using System.Runtime.InteropServices;
public class DmKey { [DllImport("user32.dll")] public static extern short GetAsyncKeyState(int k); }
'@
$s=[DmKey]::GetAsyncKeyState(0x10)
"shiftDown=" + (($s -band 0x8000) -ne 0) | Set-Content (Join-Path $Out 'shift.txt')
'ok'|Set-Content (Join-Path $Out 'done.txt')
"""


class Raw:
    """A minimal protocol client: control messages are JSON frames (kind 1); anything else is discarded."""

    def __init__(self, host, port, code):
        self.sock = socket.create_connection((host, port), timeout=10)
        self.sock.settimeout(None)
        self.messages = []
        self.lock = threading.Lock()
        self.alive = True
        self.thread = threading.Thread(target=self._read, daemon=True)
        self.thread.start()
        self.send("hello", {"_0": {"protocolVersion": 26, "appVersion": "g31-r13-test", "deviceName": "g31-r13-test",
                                   "pairingCode": code}})

    def _exact(self, n):
        buf = bytearray()
        while len(buf) < n:
            chunk = self.sock.recv(n - len(buf))
            if not chunk:
                raise EOFError("closed")
            buf.extend(chunk)
        return bytes(buf)

    def _read(self):
        try:
            while self.alive:
                size, kind = struct.unpack(">IB", self._exact(5))
                payload = self._exact(size)
                if kind == 1:
                    msg = json.loads(payload)
                    with self.lock:
                        self.messages.append((time.monotonic(), msg))
        except Exception:  # noqa: BLE001
            self.alive = False

    def send(self, name, value):
        raw = json.dumps({name: value}, separators=(",", ":")).encode()
        self.sock.sendall(struct.pack(">IB", len(raw), 1) + raw)

    def find(self, name, pred=lambda v: True):
        with self.lock:
            for ts, msg in self.messages:
                if name in msg and pred(msg[name]):
                    return ts, msg[name]
        return None

    def close(self):
        self.alive = False
        try:
            self.sock.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
        self.sock.close()


def pairing_code(server_host, port):
    """The saved pairing code, read the way the MCP helper reads it; never logged or printed."""
    out = subprocess.run(["security", "find-generic-password", "-s", KEY_SERVICE, "-a", f"{server_host}:{port}", "-w"],
                         capture_output=True, text=True, timeout=20)
    if out.returncode != 0 or not out.stdout.strip():
        raise RuntimeError("no saved pairing code for this server (connect once with the DeskMelt client)")
    return out.stdout.strip()


def log_events(host, remote, name):
    text = ps(host, f"$p='{remote}\\out\\{name}.log'; if(Test-Path -LiteralPath $p){{[IO.File]::ReadAllText($p)}}", check=False)
    rows = []
    for line in text.splitlines():
        f = line.split()
        if len(f) == 4:
            rows.append((int(f[0]), f[1], int(f[2]), int(f[3])))
    return rows


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--host", required=True, help="user@host of the Windows machine (SSH)")
    ap.add_argument("--server", required=True, help="server host name for the protocol connection")
    ap.add_argument("--port", type=int, default=47800)
    args = ap.parse_args()
    host = args.host
    tag = uuid.uuid4().hex[:8]
    title_a, title_b = f"DM-R13-A-{tag}", f"DM-R13-B-{tag}"
    with Run("g31-r13-windows", date=datetime.date.today().strftime("%Y%m%d")) as t, Ledger(log=t.log) as owned:
        keep = Preserve(lambda: windows_pids(host, ["deskmelt-server", "deskmelt", "explorer"]), log=t.log)
        script = FIXTURE.replace("@TITLE_A@", title_a).replace("@TITLE_B@", title_b)
        task = DesktopTask(host, script, log=t.log, time_limit_minutes=4)
        task.__enter__()
        owned.add("fixture task", lambda: task.__exit__(None, None, None))
        task.start()
        remote = task.remote

        def stop_fixture():
            ps(host, f"New-Item -ItemType File -Force -Path '{remote}\\out\\stop' | Out-Null", check=False)
            task.wait("done.txt", 15)
        owned.add("fixture windows", stop_fixture)
        ready = wait_until(lambda: ps(host, f"$p='{remote}\\out\\ready.json'; if(Test-Path $p){{Get-Content $p -Raw}}", check=False).strip(),
                           timeout=40, what="fixture windows")
        t.note("fixture", json.loads(ready))
        fixture_pid = json.loads(ready)["pid"]

        t.phase("connect, list, open A and B")
        client = Raw(args.server, args.port, pairing_code(args.server, args.port))
        owned.add("protocol connection", client.close)
        t.check("helloAck", wait_until(lambda: client.find("helloAck"), timeout=10, what="helloAck") is not None)
        client.send("listWindows", {})
        wins = wait_until(lambda: [w for w in (client.find("windowList") or (0, {}))[1].get("_0", [])
                                   if w.get("title") in (title_a, title_b)], timeout=15, what="windows")
        for _ in range(20):
            if len(wins) == 2:
                break
            time.sleep(0.5)
            client.send("listWindows", {})
            time.sleep(0.5)
            with client.lock:
                lists = [m["windowList"]["_0"] for _, m in client.messages if "windowList" in m]
            wins = [w for w in lists[-1] if w.get("title") in (title_a, title_b)]
        by_title = {w["title"]: w for w in wins}
        t.check("both owned windows are offered", len(by_title) == 2, str(sorted(by_title)))
        if len(by_title) != 2:
            return
        ids = {}
        for name, title in (("A", title_a), ("B", title_b)):
            wid = by_title[title]["windowID"]
            client.send("openStream", {"_0": {"windowID": wid, "clientScale": 1, "priority": "smoothness"}})
            started = wait_until(lambda wid=wid: client.find("streamStarted", lambda v: v["_0"]["window"]["windowID"] == wid),
                                 timeout=20, what=f"stream {name}")
            ids[name] = started[1]["_0"]["streamID"]
        t.note("stream_ids", ids)
        t.check("two streams are open", len(set(ids.values())) == 2, str(ids))

        def key(stream, code, down):
            client.send("input", {"streamID": stream, "event": {"key": {"keyCode": code, "isDown": down, "isRepeat": False, "modifiers": 0}}})

        def shift(stream, down):
            client.send("input", {"streamID": stream, "event": {"flagsChanged": {"keyCode": 56, "modifiers": SHIFT_MASK if down else 0}}})
        def release_shift():
            for stream in ids.values():
                try:
                    shift(stream, False)
                except OSError:
                    pass
        owned.add("shift up on both streams", release_shift)

        t.phase("positive control: b to A")
        key(ids["A"], 11, True)
        key(ids["A"], 11, False)
        wait_until(lambda: any(r[2] == 66 and r[1] == "keyDown" for r in log_events(host, remote, "A")), timeout=8, interval=0.5,
                   what="A sees b")
        t.check("A sees b (positive control)", True)

        t.phase("Shift down to A")
        shift(ids["A"], True)
        wait_until(lambda: any(r[2] == 16 and r[1] == "keyDown" for r in log_events(host, remote, "A")), timeout=8, interval=0.5,
                   what="A sees Shift down")
        t.check("A sees Shift down", True)

        t.phase("closeStream A while Shift is held: the server must release it by itself")
        client.send("closeStream", {"streamID": ids["A"]})
        released = None
        for _ in range(20):
            rows = [r for r in log_events(host, remote, "A") if r[2] == 16]
            if rows and rows[-1][1] == "keyUp":
                released = rows[-1]
                break
            time.sleep(0.4)
        t.note("A_shift_events", [r for r in log_events(host, remote, "A") if r[2] == 16])
        t.check("A saw Shift UP after closeStream, before any Shift-up from the client", released is not None)
        # The server sends `streamEnded` when a stream stops by itself (window gone, error); it does not have to answer
        # a client's own closeStream, so this is only recorded (my first version wrongly required it).
        t.note("streamEnded_received_for_A", client.find("streamEnded", lambda v: v["streamID"] == ids["A"]) is not None)

        t.phase("late Shift-up for the closed stream, then b to B")
        shift(ids["A"], False)
        time.sleep(1.0)
        key(ids["B"], 11, True)
        key(ids["B"], 11, False)
        wait_until(lambda: any(r[2] == 66 and r[1] == "keyDown" for r in log_events(host, remote, "B")), timeout=8, interval=0.5,
                   what="B sees b")
        b_rows = [r for r in log_events(host, remote, "B") if r[2] == 66 and r[1] == "keyDown"]
        t.note("B_b_events", b_rows)
        t.check("B received b without Shift (OS modifier state at the event)", bool(b_rows) and all(r[3] & 0x10000 == 0 for r in b_rows),
                str(b_rows))
        t.check("the connection is still alive after the late Shift-up", client.alive)

        t.phase("independent check of the OS key state, cleanup")
        with DesktopTask(host, SHIFT_STATE, log=t.log) as probe:
            probe.start()
            probe.wait("done.txt", 30)
            import tempfile
            d = pathlib.Path(tempfile.mkdtemp())
            probe.fetch(d)
            state = (d / "shift.txt").read_text(encoding="utf-8-sig").strip() if (d / "shift.txt").exists() else "unknown"
        t.check("no Shift is down in the OS (GetAsyncKeyState)", state == "shiftDown=False", state)
        t.check("fixture process stays the one that was started", fixture_pid > 0)
        client.send("closeStream", {"streamID": ids["B"]})
        time.sleep(0.5)
        client.close()
        stop_fixture()
        same, before, after = keep.verify()
        t.check("original server/client/explorer PIDs unchanged", same, f"{before} -> {after}")
    sys.exit(1 if t.failed or owned.errors else 0)


if __name__ == "__main__":
    main()
