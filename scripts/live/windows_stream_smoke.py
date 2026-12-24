#!/usr/bin/env python3
"""Windows server smoke (TEST-EXPANSION Phase 3a, the Windows side of the Mac's DesktopSmokeTests): through the protocol alone,
hello → listWindows → openStream on a window this check made → video → ping → closeStream → disconnect, then a second
connection that lists windows again; and the server's own log of the connection has no error.

  python3 -I scripts/live/windows_stream_smoke.py --server windows-pc
  python3 -I scripts/live/windows_stream_smoke.py --server other-pc --ssh user@other-pc --address other-pc.example
                                                                      # a server not in Config/LiveTest.local.json

The window is a Key Probe the check starts in the signed-in desktop (testlib.keyprobe; stopped and removed at the end); no
input is sent. Checked: the helloAck, the window listed once, a stream opens with the codec the server chooses, frames come,
the first is a key frame, frame numbers rise by one, capture times do not go back, every frame decodes (ffmpeg, the count
matching) and is not black, pongs answer the pings, no frame after closeStream, no streamEnded before it, a new connection
afterwards still lists the window. The server's log (%LOCALAPPDATA%\\DeskMelt\\<instance>\\server.log) is read from this
connection's `connected` line to its `disconnected` line (other clients' lines can fall in between: they are shown with the
finding); a line with "error", "failed", "panicked" or "no sample" fails the check, except the encoder's known notes
(`KNOWN`). Evidence: docs/tests/windows-stream-smoke-<server>-<date>/ (RESULT.json, run.log, stream.*, server-log.txt)."""
import argparse
import base64
import pathlib
import re
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[0]))
from testlib import Ledger, RawClient, Run, exit_with, ps  # noqa: E402
from testlib import decode  # noqa: E402
from testlib.keyprobe import SERVERS, WinKeyProbe  # noqa: E402
from testlib.lab import device_name  # noqa: E402

sys.path.insert(0, str(HERE))
from video_decode_check import find_window  # noqa: E402

BAD = re.compile(r"error|failed|panicked|no sample", re.IGNORECASE)
# Lines the server writes on every H.264 stream of an encoder that refuses the colour description (Intel Quick Sync).
KNOWN = re.compile(r"encoder \w+: cannot set (BT\.709|limited range)")


def log_size(host, instance):
    return int(ps(host, f"(Get-Item (Join-Path $env:LOCALAPPDATA 'DeskMelt\\{instance}\\server.log')).Length").strip())


def log_since(host, instance, offset):
    """The server log's text from byte `offset` on (read while the server keeps it open; base64 so that no code page applies)."""
    script = (f"$f = [IO.File]::Open((Join-Path $env:LOCALAPPDATA 'DeskMelt\\{instance}\\server.log'), 'Open', 'Read', 'ReadWrite');"
              f"$null = $f.Seek({offset}, 'Begin'); $m = New-Object IO.MemoryStream; $f.CopyTo($m); $f.Close();"
              "[Convert]::ToBase64String($m.ToArray())")
    return base64.b64decode(ps(host, script, timeout=120).strip() or b"").decode("utf-8", errors="replace")


def connection_lines(text, port):
    """The log lines from this connection's `connected` line to its `disconnected` line."""
    lines = text.splitlines()
    start = next((i for i, line in enumerate(lines) if line.endswith(f":{port} connected")), None)
    if start is None:
        return None
    end = next((i for i in range(start, len(lines)) if lines[i].endswith(f":{port} disconnected")), len(lines) - 1)
    return lines[start:end + 1]


def problems(lines):
    return [line for line in lines if BAD.search(line) and not KNOWN.search(line)]


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", required=True, type=device_name,
                    help=f"a configured Windows server ({', '.join(n for n, s in SERVERS.items() if s[0] == 'win')}) or, "
                         "with --ssh and --address, any other")
    ap.add_argument("--ssh", help="its SSH destination")
    ap.add_argument("--address", help="its DeskMelt address")
    ap.add_argument("--instance", default="default", help="the server instance whose log is read (default: default)")
    ap.add_argument("--seconds", type=float, default=4.0, help="how long the stream runs")
    args = ap.parse_args()
    configured = SERVERS.get(args.server)
    if configured and configured[0] != "win":
        ap.error(f"{args.server} is not a Windows server")
    ssh_host = args.ssh or (configured[1] if configured else None)
    address = args.address or (configured[2] if configured else None)
    if not (ssh_host and address):
        ap.error(f"{args.server}: give --ssh and --address, or configure them in Config/LiveTest.local.json")
    if not decode.available():
        ap.error("ffmpeg / ffprobe are not installed (brew install ffmpeg)")

    with Run(f"windows-stream-smoke-{args.server}") as t, Ledger(log=t.log) as owned:
        t.phase("the test window")
        probe = WinKeyProbe(f"wss{time.strftime('%H%M%S')}", host=ssh_host, ledger=owned, log=t.log)
        probe.start()
        t.check("the Key Probe window is up", True, probe.title)
        offset = log_size(ssh_host, args.instance)

        t.phase("hello and the list")
        raw = RawClient(address, name="windows-stream-smoke", video=True)
        owned.add("protocol connection", raw.close)
        port = raw.sock.getsockname()[1]
        ack = raw.find("helloAck")
        t.check("helloAck", ack is not None)
        platform = ((ack[1].get("_0") or ack[1]) if ack else {}).get("serverPlatform")
        t.check("the server says it is Windows", platform == "windows", str(platform))
        window_id = find_window(raw, probe.title)
        if not t.check("the server lists the window once", window_id is not None, probe.title):
            return

        t.phase("the stream")
        stream, codec = raw.open_stream(window_id)
        if not t.check("a stream opens", stream is not None, f"stream {stream}, {codec}"):
            return
        time.sleep(args.seconds)
        ended = raw.ended(stream)
        raw.close_stream(stream)
        time.sleep(1.0)
        after_close = raw.video_of(stream)["packets"]
        time.sleep(1.5)
        video = raw.video_of(stream)
        t.check("frames came", video["packets"] > 0, f"{video['packets']} frames, {video['keys']} key frames, {codec}")
        if not video["packets"]:
            return
        sequences, times = video["sequences"], video["times"]
        t.check("no broken packet", video["bad"] == 0, f"{video['bad']} broken")
        t.check("the first frame is a key frame", video["firstIsKey"] is True)
        t.check("frame numbers rise by one", all(b == a + 1 for a, b in zip(sequences, sequences[1:])),
                f"{sequences[0]}..{sequences[-1]}")
        t.check("capture times do not go back", all(b >= a for a, b in zip(times, times[1:])))
        t.check("the stream was not ended by the server", ended is None, str(ended))
        t.check("no frame after closeStream", video["packets"] == after_close, f"{after_close} -> {video['packets']}")
        path = raw.save_video(stream, t.dir / "stream")
        t.artifact(path)
        result = decode.decode_annexb(path, expect_frames=video["packets"])
        t.note("decode", {k: v for k, v in result.items() if k != "luma"} | {"lumaMax": max(result["luma"], default=None)})
        t.check("every frame decodes without an error", result["errors"] == "", result["errors"][:200])
        t.check("the picture is not black", not result["isBlack"] and bool(result["luma"]))
        with raw.lock:
            pongs = sum(1 for _, m in raw.messages if "pong" in m)
        t.check("pongs answer the pings", pongs > 0, f"{pongs} pongs")

        t.phase("disconnect and connect again")
        raw.close()
        time.sleep(1.5)
        again = RawClient(address, name="windows-stream-smoke-2")
        owned.add("second protocol connection", again.close)
        t.check("a new connection lists the window again", find_window(again, probe.title) == window_id)
        again.close()

        t.phase("the server's log")
        lines = connection_lines(log_since(ssh_host, args.instance, offset), port)
        if t.check("the log has this connection", lines is not None, f"port {port}"):
            (t.dir / "server-log.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
            t.artifact(t.dir / "server-log.txt")
            t.check("the log reaches the disconnect", lines[-1].endswith(f":{port} disconnected"), lines[-1][-80:])
            found = problems(lines)
            t.check("no error in the connection's log", not found, "; ".join(found)[:400])


if __name__ == "__main__":
    exit_with(main)
