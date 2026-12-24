#!/usr/bin/env python3
"""Records a server's encoder output as a video fixture (TEST-EXPANSION Phase 1b): the first frames of a stream, as they came
over the wire, for the client decoders' tests (`DMVideoTests/WindowsEncoderFixtureTests`, `dm-core/tests/video_fixtures.rs`).

  python3 -I scripts/live/record_video_fixture.py --server windows-pc --label iris-xe --encoder "Intel Iris Xe (Media Foundation)"
  python3 -I scripts/live/record_video_fixture.py --server other-pc --kind win --ssh user@other-pc --address other-pc \\
      --label hd520 --encoder "Intel HD Graphics 520 (Media Foundation)" --codec h264 --size 701x403

For each codec and size: a Key Probe window this run made is resized through a first stream, which is closed; a second
stream then starts with a key frame at that size, and its first `--frames` frames are kept. Each fixture is checked before it
is written: the first frame is a key frame, ffmpeg decodes every frame without an error, and the decoded size is the size
the server reported (`serverStats`). The first frame is also written as a PNG next to the run's evidence, to be looked at
before the fixture is committed (the fixtures are tracked: only this run's empty window may be in them).

Output: `Packages/DeskMeltKit/Tests/Fixtures/video-windows/<label>-<codec>-<w>x<h>.frames` (`u32 length | payload` per
frame, big-endian, the payload a `VideoPacket` as on the wire) and an entry per fixture in `cases.json` next to them
(an entry of the same file name is replaced). The label names the encoder, never the machine (the repository is public)."""
import argparse
import datetime
import json
import pathlib
import struct
import subprocess
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[0]))
from testlib import Ledger, RawClient, Run, exit_with  # noqa: E402
from testlib import decode  # noqa: E402
from testlib.keyprobe import SERVERS, MacKeyProbe, WinKeyProbe, probe_for  # noqa: E402
from testlib.lab import device_name  # noqa: E402
from testlib.rawclient import video_packet  # noqa: E402

sys.path.insert(0, str(HERE))
from video_decode_check import find_window  # noqa: E402

REPO = HERE.parents[1]
FIXTURES = REPO / "Packages/DeskMeltKit/Tests/Fixtures/video-windows"
SIZES = [(701, 403), (640, 384)]


def frames_file(payloads):
    """The fixture's bytes: each payload with its length before it."""
    return b"".join(struct.pack(">I", len(p)) + p for p in payloads)


def read_frames(data):
    """The payloads of a fixture's bytes (the inverse of `frames_file`)."""
    payloads, i = [], 0
    while i < len(data):
        n = struct.unpack(">I", data[i:i + 4])[0]
        payloads.append(data[i + 4:i + 4 + n])
        i += 4 + n
    return payloads


def update_cases(path, entry):
    """Adds `entry` to cases.json, replacing one of the same file; the cases stay sorted by file."""
    cases = json.loads(path.read_text(encoding="utf-8"))["cases"] if path.exists() else []
    cases = sorted([c for c in cases if c["file"] != entry["file"]] + [entry], key=lambda c: c["file"])
    path.write_text(json.dumps({"cases": cases}, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def first_frame_png(annexb, codec, png):
    subprocess.run([decode.tool("ffmpeg"), "-v", "error", "-y", "-f", "hevc" if codec == "hevc" else "h264", "-i", str(annexb),
                    "-frames:v", "1", str(png)], capture_output=True, timeout=60)
    return png.exists()


def record(t, raw, window_id, codec, size, count, label, encoder, out_dir):
    name = f"{label}-{codec}-{size[0]}x{size[1]}"
    t.phase(name)
    first, chosen = raw.open_stream(window_id, codec=codec)
    if not t.check(f"{name}: the first stream opens with {codec}", first is not None and chosen == codec, f"{first} {chosen}"):
        return
    raw.resize(first, *size)
    time.sleep(2.5)
    raw.close_stream(first)
    time.sleep(1.0)
    stream, chosen = raw.open_stream(window_id, codec=codec)
    if not t.check(f"{name}: the second stream opens with {codec}", stream is not None and chosen == codec, f"{stream} {chosen}"):
        return
    end = time.monotonic() + 10
    while time.monotonic() < end and (raw.video_of(stream)["packets"] < count or not raw.stats_sizes(stream)):
        time.sleep(0.1)
    raw.close_stream(stream)
    video = raw.video_of(stream)
    payloads = video["payloads"][:count]
    server_sizes = raw.stats_sizes(stream)
    if not t.check(f"{name}: {count} frames came, the first a key frame", len(payloads) == count and video["firstIsKey"],
                   f"{video['packets']} frames, first is key: {video['firstIsKey']}, {video['bad']} bad"):
        return
    if not t.check(f"{name}: the server reported one picture size", len(server_sizes) == 1, str(server_sizes)):
        return
    annexb = out_dir / f"{name}.{'h265' if codec == 'hevc' else 'h264'}"
    annexb.write_bytes(b"".join(video_packet(p)["annexB"] for p in payloads))     # only the kept frames
    result = decode.decode_annexb(annexb, codec, expect_frames=count)
    width, height = server_sizes[0]
    if not t.check(f"{name}: ffmpeg decodes every frame without an error", not result["errors"] and result["frames"] == count,
                   f"{result['frames']} frames {result['errors'][:200]}"):
        return
    if not t.check(f"{name}: the decoded size is the server's", result["sizes"] == [(width, height)],
                   f"decoded {result['sizes']}, server {width}x{height}"):
        return
    png = out_dir / f"{name}.png"
    t.check(f"{name}: the first frame as a picture, to be looked at", first_frame_png(annexb, codec, png), str(png))
    data = frames_file(payloads)
    FIXTURES.mkdir(parents=True, exist_ok=True)
    (FIXTURES / f"{name}.frames").write_bytes(data)
    update_cases(FIXTURES / "cases.json", {
        "file": f"{name}.frames", "codec": codec, "width": width, "height": height, "frames": count,
        "requestedSize": list(size), "encoder": encoder, "recorded": datetime.date.today().isoformat(),
    })
    t.note(name, {"bytes": len(data), "size": f"{width}x{height}", "fixture": f"{name}.frames"})


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", required=True, type=device_name, help=f"a configured server ({', '.join(sorted(SERVERS))}) or, "
                    "with --kind, --ssh and --address, any other")
    ap.add_argument("--kind", choices=["mac", "win"], help="for a server that is not configured")
    ap.add_argument("--ssh", help="its SSH destination (the Key Probe is started over SSH)")
    ap.add_argument("--address", help="its DeskMelt address")
    ap.add_argument("--label", required=True, help="the encoder's short name for the file names (never the machine's)")
    ap.add_argument("--encoder", required=True, help="the encoder, written into cases.json")
    ap.add_argument("--codec", choices=["h264", "hevc", "both"], default="both")
    ap.add_argument("--size", action="append", help="WxH (repeatable; default 701x403 and 640x384)")
    ap.add_argument("--frames", type=int, default=5)
    args = ap.parse_args()
    if args.server in SERVERS and not args.kind:
        raw_host = args.address or SERVERS[args.server][2]
        make_probe = lambda run_id, owned, log: probe_for(args.server, run_id, ledger=owned, log=log, host=args.ssh)  # noqa: E731
    elif args.kind and args.ssh and args.address:
        raw_host = args.address
        kind = MacKeyProbe if args.kind == "mac" else WinKeyProbe
        make_probe = lambda run_id, owned, log: kind(run_id, host=args.ssh, ledger=owned, log=log)  # noqa: E731
    else:
        ap.error(f"{args.server} is not configured: give --kind, --ssh and --address")
    if not decode.available():
        ap.error("ffmpeg / ffprobe are not installed (brew install ffmpeg)")
    sizes = [tuple(int(n) for n in s.lower().split("x")) for s in args.size] if args.size else SIZES
    codecs = ["h264", "hevc"] if args.codec == "both" else [args.codec]
    with Run(f"video-fixture-{args.label}") as t, Ledger(log=t.log) as owned:
        t.phase("the test window")
        probe = make_probe(f"vfx{time.strftime('%H%M%S')}", owned, t.log)
        probe.start()
        t.check("the Key Probe window is up", True, probe.title)
        raw = RawClient(raw_host, name="video-fixture", video=True)
        owned.add("protocol connection", raw.close)
        window_id = find_window(raw, probe.title)
        if not t.check("the server lists the window once", window_id is not None, probe.title):
            return
        for codec in codecs:
            for size in sizes:
                record(t, raw, window_id, codec, size, args.frames, args.label, args.encoder, t.dir)


if __name__ == "__main__":
    exit_with(main)
