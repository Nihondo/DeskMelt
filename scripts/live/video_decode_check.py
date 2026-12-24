#!/usr/bin/env python3
"""Video decode check (TEST-EXPANSION Phase 1a): what a server encodes for a window decodes cleanly, at the window's size, after
resizes, with H.264 and HEVC; and the entire screen's stream decodes too.

  python3 -I scripts/live/video_decode_check.py --server mac-vm                    # H.264 and HEVC, resizes, the screen
  python3 -I scripts/live/video_decode_check.py --server windows-pc --codec hevc
  python3 -I scripts/live/video_decode_check.py --server mac-vm --short             # H.264 only, no resize, no screen (run_all)
  python3 -I scripts/live/video_decode_check.py --server other-pc --kind win --ssh user@other-pc --address other-pc.example
                                                                                    # a server not in Config/LiveTest.local.json

The window is a Key Probe this check starts (testlib.keyprobe; stopped and removed at the end), streamed through the protocol
(RawClient with video kept: no client app). Each stream is decoded by ffmpeg (testlib.decode), a decoder that belongs to no
DeskMelt client, so this shows the stream is well formed, not that a given client's decoder takes it. Sizes are asked for in
points / DIP and include ones that are not multiples of 4 (701x403, 642x396: W-115's SPS cropping, HEVC's 16-pixel coding).
Checked per stream: the codec asked for, the first frame a key frame, frame numbers rising, capture times not going back, no
`streamEnded` before it was closed, every frame decoded without an error (the count matches the frames received), not black,
the decoded sizes among the sizes the server reported, and after resizes more than one size. The screen's recording is decoded
from a temporary file and not kept (it shows the whole desktop); the window recordings are kept in the run's folder.
Evidence: docs/tests/video-decode-<server>-<date>/ (RESULT.json, run.log, *.h264 / *.h265); --short: video-decode-short-<server>-<date>/."""
import argparse
import pathlib
import sys
import tempfile
import time

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[0]))
from testlib import Ledger, RawClient, Run, exit_with  # noqa: E402
from testlib import decode  # noqa: E402
from testlib.keyprobe import SERVERS, MacKeyProbe, WinKeyProbe, probe_for  # noqa: E402
from testlib.lab import device_name  # noqa: E402

RESIZES = [(701, 403), (640, 384), (642, 396), (857, 611)]
MAIN_DISPLAY = 0xFFFF_FFFF           # the displays are listed first, with IDs counting down from u32::MAX


def find_window(raw, title, timeout=30):
    """The ID of the one listed window whose title is `title` (an exact match), or None."""
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        raw.send("listWindows", {})
        time.sleep(0.8)
        with raw.lock:
            lists = [m["windowList"]["_0"] for _, m in raw.messages if "windowList" in m]
        hits = [w for w in (lists[-1] if lists else []) if (w.get("title") or "") == title]
        if len(hits) == 1:
            return hits[0]["windowID"]
    return None


def record(t, raw, window_id, codec, name, resizes=(), settle=2.5, keep_dir=None):
    """Opens a stream on the window asking for `codec`, resizes it, closes it and checks what came. Returns True when it passed."""
    t.phase(name)
    stream, chosen = raw.open_stream(window_id, codec)
    if not t.check(f"{name}: a stream opens", stream is not None):
        return False
    t.check(f"{name}: the server encodes {codec}", chosen == codec, f"chose {chosen}")
    time.sleep(settle)
    for width, height in resizes:
        raw.resize(stream, width, height)
        time.sleep(settle)
    ended = raw.ended(stream)
    raw.close_stream(stream)
    time.sleep(1.0)
    video = raw.video_of(stream)
    server_sizes = raw.stats_sizes(stream)
    t.check(f"{name}: frames came", video["packets"] > 0, f"{video['packets']} frames, {video['keys']} key frames")
    if not video["packets"]:
        return False
    t.check(f"{name}: no broken packet", video["bad"] == 0, f"{video['bad']} broken")
    t.check(f"{name}: the first frame is a key frame", video["firstIsKey"] is True)
    sequences, times = video["sequences"], video["times"]
    t.check(f"{name}: frame numbers rise", all(b > a for a, b in zip(sequences, sequences[1:])),
            f"{sequences[0]}..{sequences[-1]}, {sum(1 for a, b in zip(sequences, sequences[1:]) if b != a + 1)} gap(s)")
    t.check(f"{name}: capture times do not go back", all(b >= a for a, b in zip(times, times[1:])))
    t.check(f"{name}: the stream was not ended by the server", ended is None, str(ended))
    if keep_dir is not None:
        path = raw.save_video(stream, pathlib.Path(keep_dir) / name)
        result = decode.decode_annexb(path, expect_frames=video["packets"])
        t.artifact(path)
    else:
        with tempfile.TemporaryDirectory() as folder:
            path = raw.save_video(stream, pathlib.Path(folder) / name)
            result = decode.decode_annexb(path, expect_frames=video["packets"])
    luma = result["luma"]
    t.note(f"{name} decode", {k: v for k, v in result.items() if k != "luma"} | {"lumaMin": min(luma, default=None),
                                                                              "lumaMax": max(luma, default=None),
                                                                              "serverSizes": server_sizes})
    t.check(f"{name}: every frame decodes without an error", result["errors"] == "", result["errors"][:200])
    t.check(f"{name}: the picture is not black", not result["isBlack"] and bool(luma), f"luma max {max(luma, default=0):.1f}")
    t.check(f"{name}: the decoded sizes are sizes the server reported", set(result["sizes"]) <= set(server_sizes),
            f"decoded {result['sizes']}, server {server_sizes}")
    if resizes:
        t.check(f"{name}: the resizes changed the picture's size", len(result["sizes"]) > 1, f"{result['sizes']}")
    return result["ok"]


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", required=True, type=device_name, help=f"a configured server ({', '.join(sorted(SERVERS))}) or, "
                    "with --kind, --ssh and --address, any other")
    ap.add_argument("--kind", choices=["mac", "win"], help="for a server that is not configured")
    ap.add_argument("--ssh", help="its SSH destination (the Key Probe is started over SSH)")
    ap.add_argument("--address", help="its DeskMelt address")
    ap.add_argument("--codec", choices=["h264", "hevc", "both"], default="both")
    ap.add_argument("--short", action="store_true", help="H.264 only, no resize and no screen stream (the run_all version)")
    args = ap.parse_args()
    if args.server in SERVERS and not args.kind:
        raw_host = args.address or SERVERS[args.server][2]
        if not (raw_host and SERVERS[args.server][1]):
            ap.error("configure the server's address and SSH host in Config/LiveTest.local.json")
        make_probe = lambda run_id, owned, log: probe_for(args.server, run_id, ledger=owned, log=log, host=args.ssh)  # noqa: E731
    elif args.kind and args.ssh and args.address:
        raw_host = args.address
        kind = MacKeyProbe if args.kind == "mac" else WinKeyProbe
        make_probe = lambda run_id, owned, log: kind(run_id, host=args.ssh, ledger=owned, log=log)  # noqa: E731
    else:
        ap.error(f"{args.server} is not configured: give --kind, --ssh and --address")
    if not decode.available():
        ap.error("ffmpeg / ffprobe are not installed (brew install ffmpeg)")
    codecs = ["h264"] if args.short else (["h264", "hevc"] if args.codec == "both" else [args.codec])
    # The short version has a folder of its own: a run of the same name and day writes over RESULT.json.
    with Run(f"video-decode{'-short' if args.short else ''}-{args.server}") as t, Ledger(log=t.log) as owned:
        t.phase("the test window")
        probe = make_probe(f"vdc{time.strftime('%H%M%S')}", owned, t.log)
        ready = probe.start()
        t.check("the Key Probe window is up", True, f"{ready.get('platform')} {probe.title}")
        raw = RawClient(raw_host, name="video-decode-check", video=True)
        owned.add("protocol connection", raw.close)
        window_id = find_window(raw, probe.title)
        if not t.check("the server lists the window once", window_id is not None, probe.title):
            return
        for codec in codecs:
            record(t, raw, window_id, codec, f"{codec}-open", keep_dir=t.dir)
            if not args.short:
                record(t, raw, window_id, codec, f"{codec}-resizes", resizes=RESIZES, keep_dir=t.dir)
        if not args.short:
            for codec in codecs:
                record(t, raw, MAIN_DISPLAY, codec, f"{codec}-screen", settle=3.0)


if __name__ == "__main__":
    exit_with(main)
