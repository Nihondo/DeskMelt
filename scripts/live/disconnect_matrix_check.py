#!/usr/bin/env python3
"""Disconnect matrix (TEST-EXPANSION Phase 2a, GAP-R): a client that goes away in different ways while a window's video is
flowing, and what the server does about it, on a Mac or a Windows server alike.

  python3 -I scripts/live/disconnect_matrix_check.py --server mac-vm
  python3 -I scripts/live/disconnect_matrix_check.py --server windows-pc --slow     # with the 30-second silence row
  python3 -I scripts/live/disconnect_matrix_check.py --server mac-vm --rows fin,repeat

Rows (each opens a stream on a Key Probe window this check made, then cuts the connection):
  fin     the client closes (FIN) while video flows: the server logs the disconnect, its log shows no error since the connect
          (CaptureStartWatch's "no sample" included), and a new connection gets the same window's video
  rst     the same with a reset (SO_LINGER 0)
  reopen  the client closes and at once a new connection opens the same window: its video comes (G-81's second-window case)
  repeat  `reopen` five times in a row; on a Mac server replayd's pipes (lsof over ssh) are no more after than before (G-81)
  silent  (--slow) the client stops reading and pinging: the server closes it on its own; the seconds it took are recorded
          (P-server-silence is 30 s; W-109's record: about 31 s on Windows) and must be within 25–45 s
  upload  the client offers a file to save (8 MiB), sends 512 KiB of it and closes (FIN) once the server acknowledged them:
          the transfer's staging folder (`Incoming/<id>-…`) is there before and gone after; a Windows server logs the end
  picture the client asks for the stream's picture (`requestScreenshot`), accepts the offer, closes (FIN) once file frames
          came and before it acknowledged any: the picture's folder (Mac: $TMPDIR/DeskMelt-Screenshots/<request>-…,
          Windows: Incoming/screenshot-<request>-…) is there before and gone after; a Windows server logs the end

The server's log is read through the protocol (`requestLogs`) by an observer connection that stays up. A connection's
disconnect is the Windows server's `<address>:<port> disconnected` (with `: <reason>` after a reset), or on a Mac server the first `client disconnected` after
`client connected from <address>:<port>` (the Mac line names no port: another client leaving at that moment would be
taken for it; the observer is connected before and stays). Lines of other clients can fall into the scan: they are shown
with a finding. No input is sent. `upload` and `picture` read the staging folders over ssh (the server instance `default`)
and need file transfer turned on (capability `fileDrop`; otherwise they are noted and skipped). Evidence: docs/tests/disconnect-matrix-<server>-<date>/ (RESULT.json, run.log)."""
import argparse
import pathlib
import random
import re
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[0]))
from testlib import Ledger, RawClient, Run, exit_with, ps, run, ssh  # noqa: E402
from testlib.keyprobe import SERVERS, probe_for  # noqa: E402
from testlib.lab import device_name  # noqa: E402

sys.path.insert(0, str(HERE))
from video_decode_check import find_window  # noqa: E402

ROWS = ["fin", "rst", "reopen", "repeat", "silent", "upload", "picture"]
BAD = re.compile(r"error|failed|panicked|no sample", re.IGNORECASE)
# Lines that are not a problem: the disconnect itself (its reason can say "NWError"), the encoder's colour notes on Windows.
# A Windows server logs an upload cut off by the disconnect as `transfer <id> failed: The connection ended.`
KNOWN = re.compile(r"client disconnected|disconnected(: |$)|encoder \w+: cannot set (BT\.709|limited range)"
                   r"|transfer \d+ failed: The connection ended\.")
SILENCE_RANGE = (25.0, 45.0)
CHUNK = 16 * 1024
UPLOAD_SIZE, UPLOAD_SENT = 8 * 1024 * 1024, 512 * 1024
MAC_SHOTS = "shots/"        # the prefix `staged()` gives the entries of a Mac server's picture folder


def staged_name(names, kind, prefix):
    """The staging entry whose name starts with `prefix`, or None."""
    return next((name for name in names if name.startswith(prefix)), None)


def picture_prefix(kind, request_id):
    return f"{MAC_SHOTS}{request_id}-" if kind == "mac" else f"screenshot-{request_id}-"


def transfer_end_line(lines, transfer_id):
    """A Windows server's line about the transfer's end (`transfer <id> ended: …` / `failed: …`), or None."""
    return next((line for line in lines if re.search(rf"transfer {transfer_id} (ended|failed)", line)), None)


def connected_index(lines, port, kind):
    mark = f":{port} connected" if kind == "win" else f"client connected from "
    for i, line in enumerate(lines):
        if (kind == "win" and line.endswith(mark)) or (kind == "mac" and mark in line and line.endswith(f":{port}")):
            return i
    return None


def disconnect_line(lines, port, kind):
    """The line that logs the connection's disconnect, or None (see the module's note on Mac servers)."""
    start = connected_index(lines, port, kind)
    if start is None:
        return None
    for line in lines[start + 1:]:
        if (kind == "win" and is_windows_disconnect(line, port)) or (kind == "mac" and "client disconnected" in line):
            return line
    return None


def is_windows_disconnect(line, port):
    mark = f":{port} disconnected"
    return line.endswith(mark) or f"{mark}: " in line


def problems(lines, port, kind):
    """The lines after the connection's connect that look like a fault."""
    start = connected_index(lines, port, kind)
    return [line for line in lines[(start or 0):] if BAD.search(line) and not KNOWN.search(line)]


class Matrix:
    def __init__(self, t, kind, address, window_id, observer, ssh_host=None):
        self.t, self.kind, self.address, self.window_id, self.observer = t, kind, address, window_id, observer
        self.ssh_host = ssh_host
        self.started = time.time()

    def stream(self, name):
        """A new connection with the window's stream open and its first frames in; (client, port) or (None, None)."""
        raw = RawClient(self.address, name=name, video=True)
        stream, _codec = raw.open_stream(self.window_id)
        if stream is None:
            raw.close()
            return None, None
        end = time.monotonic() + 8
        while time.monotonic() < end and raw.video_of(stream)["packets"] < 3:
            time.sleep(0.1)
        return (raw, raw.sock.getsockname()[1]) if raw.video_of(stream)["packets"] else (raw, None)

    def video_comes(self, label, timeout=8):
        """A new connection opens the window and its video comes; closes it again."""
        raw = RawClient(self.address, name=f"disconnect-{label}-after", video=True)
        try:
            stream, codec = raw.open_stream(self.window_id)
            end = time.monotonic() + timeout
            while stream is not None and time.monotonic() < end and raw.video_of(stream)["packets"] < 3:
                time.sleep(0.1)
            video = raw.video_of(stream) if stream is not None else {"packets": 0, "firstIsKey": None}
            return self.t.check(f"{label}: a new connection gets the window's video", video["packets"] >= 3 and video["firstIsKey"],
                                f"stream {stream} {codec}, {video['packets']} frames")
        finally:
            raw.close()

    def logs(self):
        return self.observer.server_logs(since_seconds=time.time() - self.started + 30) or []

    def wait_disconnect(self, port, timeout):
        """Polls the server's log for the connection's disconnect: (seconds waited, line) or (None, None)."""
        began = time.monotonic()
        while time.monotonic() - began < timeout:
            line = disconnect_line(self.logs(), port, self.kind)
            if line:
                return time.monotonic() - began, line
            time.sleep(1.0)
        return None, None

    def check_log(self, label, port):
        # A log that could not be read, or one without the connection's connect, proves nothing (agy R12).
        lines = self.observer.server_logs(since_seconds=time.time() - self.started + 30)
        if not self.t.check(f"{label}: the server's log can be read", lines is not None):
            return
        if not self.t.check(f"{label}: the connection's connect is in the server's log",
                            connected_index(lines, port, self.kind) is not None, f"port {port}"):
            return
        found = problems(lines, port, self.kind)
        self.t.check(f"{label}: no error in the server's log since the connect", not found, "; ".join(found)[:400])

    def cut(self, label, how):
        """fin / rst: cut a streaming connection and check what the server did."""
        self.t.phase(label)
        raw, port = self.stream(f"disconnect-{label}")
        if not self.t.check(f"{label}: the stream's video flows", port is not None):
            if raw:
                raw.close()
            return
        raw.close() if how == "fin" else raw.abort()
        seconds, line = self.wait_disconnect(port, timeout=15)
        self.t.check(f"{label}: the server logs the disconnect", line is not None,
                     f"after {seconds:.1f} s: {line[-90:]}" if line else "not within 15 s")
        time.sleep(5.0)       # CaptureStartWatch gives a capture 5 s of capturable time
        self.check_log(label, port)
        self.video_comes(label)

    def reopen(self, label="reopen"):
        self.t.phase(label)
        raw, port = self.stream(f"disconnect-{label}")
        if not self.t.check(f"{label}: the stream's video flows", port is not None):
            if raw:
                raw.close()
            return False
        raw.close()
        return self.video_comes(label)

    def repeat(self, ssh_host, times=5):
        self.t.phase("repeat")
        before = replayd_pipes(ssh_host, self.t.log) if self.kind == "mac" else None
        passed = sum(1 for i in range(times) if self.reopen(f"repeat {i + 1}"))
        self.t.check("repeat: every reopen got video", passed == times, f"{passed}/{times}")
        if self.kind == "mac":
            time.sleep(3.0)
            after = replayd_pipes(ssh_host, self.t.log)
            if before is None or after is None:
                self.t.note("replayd pipes", "lsof could not be read over ssh: not checked")
            else:
                self.t.check("repeat: replayd holds no more pipes than before", after <= before, f"{before} -> {after}")

    def silent(self):
        self.t.phase("silent")
        raw, port = self.stream("disconnect-silent")
        if not self.t.check("silent: the stream's video flows", port is not None):
            if raw:
                raw.close()
            return
        raw.pause()
        seconds, line = self.wait_disconnect(port, timeout=SILENCE_RANGE[1] + 20)
        raw.close()
        self.t.check("silent: the server closes the connection by itself", line is not None, (line or "")[-90:])
        if line:
            low, high = SILENCE_RANGE
            self.t.check(f"silent: within {low:.0f}–{high:.0f} s", low <= seconds <= high, f"{seconds:.1f} s (polled every second)")
        self.check_log("silent", port)
        self.video_comes("silent")

    def file_rows_ready(self, raw, label):
        if "fileDrop" in raw.capabilities():
            return True
        self.t.note(label, "the server has file transfer turned off (no fileDrop): skipped")
        raw.close()
        return False

    def staged_entry(self, prefix):
        """(the names could be read, the staging entry whose name starts with `prefix` or None)."""
        names = staged(self.kind, self.ssh_host, self.t.log)
        return names is not None, staged_name(names or set(), self.kind, prefix)

    def after_transfer_cut(self, label, port, prefix, transfer_id):
        """What follows a cut in the middle of a transfer: the disconnect, the staging entry gone, the end logged (Windows)."""
        seconds, line = self.wait_disconnect(port, timeout=15)
        self.t.check(f"{label}: the server logs the disconnect", line is not None,
                     f"after {seconds:.1f} s: {line[-90:]}" if line else "not within 15 s")
        end = time.monotonic() + 10
        read, left = self.staged_entry(prefix)
        while (left or not read) and time.monotonic() < end:
            time.sleep(1.0)
            read, left = self.staged_entry(prefix)
        self.t.check(f"{label}: the staging entry is gone", read and left is None,
                     (left or prefix) if read else "the staging folders could not be read over ssh")
        if self.kind == "win":
            ended = transfer_end_line(self.logs(), transfer_id)
            self.t.check(f"{label}: the server logs the transfer's end", ended is not None, (ended or "")[-90:])
        time.sleep(5.0)
        self.check_log(label, port)
        self.video_comes(label)

    def upload(self):
        """Row 4: FIN while the server receives a file."""
        label = "upload"
        self.t.phase(label)
        raw = RawClient(self.address, name=f"disconnect-{label}")
        if not self.file_rows_ready(raw, label):
            return
        port = raw.sock.getsockname()[1]
        transfer_id = random.randint(0x1000_0000, 0x7FFF_0000)
        name = f"dm-disconnect-{transfer_id}.bin"
        item = {"isExecutable": False, "kind": {"file": {}}, "relativePath": name, "size": UPLOAD_SIZE}
        raw.send("offerFiles", {"_0": {"items": [item], "purpose": {"save": {}}, "totalBytes": UPLOAD_SIZE, "transferID": transfer_id}})
        answer = raw.wait("fileOfferAnswer", lambda v: v.get("transferID") == transfer_id, timeout=10)
        if not self.t.check(f"{label}: the server accepts the offer", bool(answer and answer.get("isAccepted")), str(answer)[:200]):
            raw.close()
            return
        data = bytes(range(256)) * (CHUNK // 256)
        for offset in range(0, UPLOAD_SENT, CHUNK):
            raw.send_file(transfer_id, 0, offset, data)
        ack = raw.wait("fileAck", lambda v: v.get("transferID") == transfer_id and v.get("receivedBytes", 0) >= UPLOAD_SENT, timeout=10)
        self.t.check(f"{label}: the server acknowledges the bytes sent", ack is not None, f"{UPLOAD_SENT} of {UPLOAD_SIZE} bytes")
        prefix = f"{transfer_id}-"
        _, before = self.staged_entry(prefix)
        self.t.check(f"{label}: the transfer's staging folder is there", before is not None, before or prefix)
        raw.close()
        self.after_transfer_cut(label, port, prefix, transfer_id)

    def picture(self):
        """Row 5: FIN while the server sends the stream's picture."""
        label = "picture"
        self.t.phase(label)
        raw, port = self.stream(f"disconnect-{label}")
        if not self.t.check(f"{label}: the stream's video flows", port is not None):
            if raw:
                raw.close()
            return
        if not self.file_rows_ready(raw, label):
            return
        stream = next(iter(raw.video))
        request_id = random.randint(100_000, 999_999)
        raw.send("requestScreenshot", {"requestID": request_id, "streamID": stream})
        offer = raw.wait("offerFiles", lambda v: ((v.get("_0") or {}).get("purpose") or {}).get("screenshot", {}).get("requestID") == request_id,
                         timeout=15)
        if not self.t.check(f"{label}: the server offers the picture", offer is not None, "within 15 s"):
            raw.close()
            return
        offer = offer["_0"]
        transfer_id = offer["transferID"]
        prefix = picture_prefix(self.kind, request_id)
        _, before = self.staged_entry(prefix)
        self.t.check(f"{label}: the picture's folder is there", before is not None, before or prefix)
        raw.send("fileOfferAnswer", {"transferID": transfer_id, "isAccepted": True})
        end = time.monotonic() + 10
        while time.monotonic() < end and not raw.file_received(transfer_id)["frames"]:
            time.sleep(0.05)
        got = raw.file_received(transfer_id)
        self.t.check(f"{label}: file frames come (none acknowledged)", got["frames"] > 0,
                     f"{got['bytes']} of {offer['totalBytes']} bytes in {got['frames']} frames")
        raw.close()
        self.after_transfer_cut(label, port, prefix, transfer_id)


def staged(kind, ssh_host, log):
    """The names in the server's staging folders (a Mac server's picture folder with MAC_SHOTS before), or None."""
    try:
        if kind == "mac":
            out = ssh(ssh_host, "ls -1 ~/Library/Caches/DeskMelt/default/Incoming 2>/dev/null; echo '@@shots@@'; "
                                "ls -1 \"$(getconf DARWIN_USER_TEMP_DIR)DeskMelt-Screenshots\" 2>/dev/null; true", timeout=30, log=log)
            # A marker no file name has (a name may hold `--`, agy R12).
            incoming, _, shots = out.partition("@@shots@@")
            return set(incoming.split()) | {MAC_SHOTS + n for n in shots.split()}
        out = ps(ssh_host, "Get-ChildItem (Join-Path $env:LOCALAPPDATA 'DeskMelt\\default\\Incoming') -Name -ErrorAction SilentlyContinue",
                 timeout=60, log=log)
        return set(out.split())
    except RuntimeError:
        return None


def replayd_pipes(ssh_host, log):
    """How many pipes the Mac's replayd holds (G-81's measure), or None."""
    # Nothing (None) when replayd is not running: `lsof -p` without a PID would still let `grep -c` say 0 (agy R12).
    command = 'pids=$(pgrep -x replayd | paste -sd, -); [ -n "$pids" ] && lsof -p "$pids" 2>/dev/null | grep -c PIPE'
    result = run(["ssh", "-o", "BatchMode=yes", ssh_host, command], timeout=60, log=log)
    text = result.out.strip()
    return int(text) if text.isdigit() else None


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", required=True, type=device_name, help=f"a configured server ({', '.join(sorted(SERVERS))})")
    ap.add_argument("--rows", default="fin,rst,reopen,repeat,upload,picture", help=f"comma-separated, of {', '.join(ROWS)}")
    ap.add_argument("--slow", action="store_true", help="add the `silent` row (about 40 s)")
    args = ap.parse_args()
    if args.server not in SERVERS:
        ap.error(f"{args.server} is not configured in Config/LiveTest.local.json")
    kind, ssh_host, address = SERVERS[args.server]
    rows = [r for r in args.rows.split(",") if r] + (["silent"] if args.slow and "silent" not in args.rows else [])
    unknown = [r for r in rows if r not in ROWS]
    if unknown:
        ap.error(f"unknown rows: {', '.join(unknown)}")

    with Run(f"disconnect-matrix-{args.server}") as t, Ledger(log=t.log) as owned:
        t.phase("the test window")
        probe = probe_for(args.server, f"dmx{time.strftime('%H%M%S')}", ledger=owned, log=t.log)
        probe.start()
        t.check("the Key Probe window is up", True, probe.title)
        observer = RawClient(address, name="disconnect-observer")
        owned.add("observer connection", observer.close)
        if not t.check("the server answers requestLogs", observer.server_logs(since_seconds=10) is not None):
            return
        window_id = find_window(observer, probe.title)
        if not t.check("the server lists the window once", window_id is not None, probe.title):
            return
        matrix = Matrix(t, kind, address, window_id, observer, ssh_host)
        for row in rows:
            if row in ("fin", "rst"):
                matrix.cut(row, row)
            elif row == "reopen":
                matrix.reopen()
            elif row == "repeat":
                matrix.repeat(ssh_host)
            elif row == "silent":
                matrix.silent()
            elif row == "upload":
                matrix.upload()
            elif row == "picture":
                matrix.picture()


if __name__ == "__main__":
    exit_with(main)
