#!/usr/bin/env python3
"""Colors of a stream (W-20): which YCbCr matrix a server's pictures are made with, and whether the stream says so.

  python3 -I scripts/live/color_probe_check.py --server mac-vm
  python3 -I scripts/live/color_probe_check.py --server windows-pc --codec hevc

A window of 12 sRGB color patches (scripts/live/colorprobe/: ColorProbe.swift on a Mac, built on the server and cached by its
hash; colorprobe_win.ps1 on Windows, through a DesktopTask) is opened on the server and a protocol client (RawClient) records its
stream for a few seconds. The last picture is decoded by ffmpeg three times: as BT.709, as BT.601 (both limited range), and as
the stream itself says (its VUI; ffmpeg takes BT.601 when it says nothing, as many decoders do for pictures under 720 lines).
Each patch's middle is compared with the color it was drawn in: "as drawn" is no channel more than 6 off.

Checks: the patches come back near their colors with one of the two matrices (the server's matrix); the stream's VUI names
BT.709 primaries, transfer and matrix and limited range; decoding as the stream says gives the colors back. The window and the
connection are closed at the end. Evidence: docs/tests/color-probe-<server>-<codec>-<date>/ (RESULT.json, run.log, stream.h264 or
.h265, patches.json)."""
import argparse
import hashlib
import json
import pathlib
import shlex
import subprocess
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[0]))
from testlib import Ledger, RawClient, Run  # noqa: E402
from testlib.keyprobe import SERVERS  # noqa: E402
from testlib.lab import device_name  # noqa: E402

SOURCES = HERE / "colorprobe"
# Primaries, secondaries, white, gray, and a few mixed colors (order: left to right, top to bottom, 4 per row).
PATCHES = [(255, 0, 0), (0, 255, 0), (0, 0, 255), (255, 255, 255),
           (255, 255, 0), (0, 255, 255), (255, 0, 255), (128, 128, 128),
           (200, 80, 40), (40, 160, 200), (60, 180, 75), (32, 32, 32)]
CONTENT = (480, 360)  # the probe window's content, points (Mac) or client pixels at 100 % (Windows)
TOLERANCE = 6  # the largest difference of a channel in any patch for "comes back as drawn" (BT.601 read as BT.709 is off by up to 24)


def patch_text():
    return ";".join(",".join(map(str, p)) for p in PATCHES)


class MacColorProbe:
    PLIST = """<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>org.deskmelt.colorprobe</string>
<key>CFBundleExecutable</key><string>ColorProbe</string>
<key>CFBundleName</key><string>DeskMelt Color Probe</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
"""

    def __init__(self, host, title, log, extra=""):
        self.host, self.title, self.log, self.extra = host, title, log, extra
        self.source = (SOURCES / "ColorProbe.swift").read_text(encoding="utf-8")
        self.app = f"$HOME/Library/Caches/DeskMelt/colorprobe/{hashlib.sha256(self.source.encode()).hexdigest()[:12]}/ColorProbe.app"

    def _ssh(self, command, input=None, timeout=120):
        r = subprocess.run(["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10", self.host, command],
                           input=input, capture_output=True, text=True, timeout=timeout)
        return r.returncode, r.stdout + r.stderr

    def start(self):
        code, _ = self._ssh(f'test -x "{self.app}/Contents/MacOS/ColorProbe"', timeout=20)
        if code != 0:
            _, out = self._ssh(
                f'set -e; APP="{self.app}"; rm -rf "$APP"; mkdir -p "$APP/Contents/MacOS"; cat > "$APP/Contents/ColorProbe.swift"; '
                f'cat > "$APP/Contents/Info.plist" <<\'PLIST\'\n{self.PLIST}PLIST\n'
                f'swiftc -O -o "$APP/Contents/MacOS/ColorProbe" "$APP/Contents/ColorProbe.swift" 2>&1 | grep -E "error" | head -5 || true; '
                f'test -x "$APP/Contents/MacOS/ColorProbe" && codesign --force -s - "$APP" 2>&1 | tail -1', input=self.source, timeout=300)
            if self._ssh(f'test -x "{self.app}/Contents/MacOS/ColorProbe"', timeout=20)[0] != 0:
                raise RuntimeError(f"the color probe did not build on {self.host}: {out.strip()[:400]}")
        code, out = self._ssh(f'open -n "{self.app}" --args --title {shlex.quote(self.title)} --deadline 300 '
                              f'--patches {shlex.quote(patch_text())} {self.extra}', timeout=60)
        if code != 0:
            raise RuntimeError(f"open failed: {out.strip()[:300]}")

    def stop(self):
        # Only the probe with this run's title (it is in the process's arguments). The first character is bracketed: the
        # pattern must not match the shell that carries it, which `pkill -f` would end first (agy R10, as `owned.unix_pids`).
        self._ssh(f"pkill -f -- {shlex.quote('[-]-title ' + self.title)}; true", timeout=20)


class WinColorProbe:
    def __init__(self, host, title, log):
        from testlib.windesk import DesktopTask
        script = (SOURCES / "colorprobe_win.ps1").read_text(encoding="utf-8")
        script = script.replace("@TITLE@", title).replace("@PATCHES@", patch_text()).replace("@DEADLINE@", "300")
        self.task = DesktopTask(host, script, log=log, time_limit_minutes=7)
        self.entered = False

    def start(self):
        self.task.__enter__()
        self.entered = True
        self.task.start()
        if not self.task.wait("ready.txt", 60):
            raise RuntimeError(f"the color probe did not come up: {self.task.read('error.txt')[:300]}")

    def stop(self):
        if self.entered:
            # The task and its folder go even when asking the probe to stop fails (agy R10).
            try:
                self.task.write("stop.txt", "x")
                self.task.wait("exited.txt", 15)
            finally:
                self.task.__exit__(None, None, None)
                self.entered = False


def ffprobe_colors(path, codec):
    out = subprocess.run(["ffprobe", "-v", "error", "-f", "hevc" if codec == "hevc" else "h264", "-i", str(path),
                          "-select_streams", "v:0", "-show_entries", "stream=color_range,color_space,color_transfer,color_primaries",
                          "-of", "json"], capture_output=True, text=True, timeout=60).stdout
    stream = (json.loads(out or "{}").get("streams") or [{}])[0]
    return {key: stream.get(key, "unknown") for key in ("color_range", "color_primaries", "color_transfer", "color_space")}


def last_picture(path, codec, matrix=None):
    """(width, height, rgb24 bytes) of the stream's last picture, its YCbCr read as `matrix` (limited range) or as the stream says."""
    fmt = "hevc" if codec == "hevc" else "h264"
    size = subprocess.run(["ffprobe", "-v", "error", "-f", fmt, "-i", str(path), "-select_streams", "v:0",
                           "-show_entries", "stream=width,height", "-of", "csv=p=0"], capture_output=True, text=True, timeout=60).stdout
    width, height = (int(v) for v in size.strip().split(",")[:2])
    scale = f"scale=in_color_matrix={matrix}:in_range=tv:out_range=pc," if matrix else "scale=out_range=pc,"
    raw = subprocess.run(["ffmpeg", "-v", "error", "-f", fmt, "-i", str(path), "-vf", scale + "format=rgb24",
                          "-f", "rawvideo", "-"], capture_output=True, timeout=120).stdout
    frame = width * height * 3
    if len(raw) < frame:
        raise RuntimeError(f"ffmpeg gave {len(raw)} bytes, less than one {width}x{height} picture")
    return width, height, raw[len(raw) // frame * frame - frame:len(raw) // frame * frame]


def patch_colors(width, height, rgb):
    """The mean color of a 5×5 square in the middle of each patch. The content is the bottom of the picture (the title bar is
    above it); its scale is the picture's width over the content's (a Windows frame's 1-pixel border is ignored)."""
    scale = width / CONTENT[0]
    top = height - CONTENT[1] * scale
    colors = []
    for index in range(len(PATCHES)):
        cx = int((index % 4 + 0.5) * 120 * scale)
        cy = int(top + (index // 4 + 0.5) * 120 * scale)
        acc = [0, 0, 0]
        for y in range(cy - 2, cy + 3):
            for x in range(cx - 2, cx + 3):
                offset = (y * width + x) * 3
                for c in range(3):
                    acc[c] += rgb[offset + c]
        colors.append(tuple(round(v / 25) for v in acc))
    return colors


def error(colors):
    """The largest difference of one channel in any patch."""
    return max(abs(a - b) for got, want in zip(colors, PATCHES) for a, b in zip(got, want))


def find_window(raw, title, timeout):
    """The ID of the listed window with this title, or None."""
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        raw.send("listWindows", {})
        listed = raw.wait("windowList", lambda v: any(w.get("title") == title for w in v.get("_0", [])), timeout=2)
        if listed:
            return next(w["windowID"] for w in listed["_0"] if w.get("title") == title)
        time.sleep(1)
    return None


def check(t, owned, args, kind, ssh, address):
    title = f"DeskMelt Color Probe {time.strftime('%H%M%S')}"
    probe = (MacColorProbe if kind == "mac" else WinColorProbe)(ssh, title, t.log)
    t.phase("the color window")
    owned.add("the color probe", probe.stop)
    probe.start()
    raw = RawClient(address, name="color-probe-check", video=True)
    owned.add("protocol connection", raw.close)
    window_id = find_window(raw, title, timeout=40)
    if not t.check("the server lists the color window", window_id is not None, title):
        return
    stream, _ = raw.open_stream(window_id, codec=args.codec)
    if not t.check("the stream opens", stream is not None):
        return
    time.sleep(args.seconds)
    raw.close_stream(stream)
    video = raw.video_of(stream)
    codec = video["codec"] or "h264"
    if args.codec and codec != args.codec:
        t.note("codec", f"asked for {args.codec}, the server sent {codec}")
    path = raw.save_video(stream, t.dir / "stream")
    if not t.check("pictures came", video["packets"] > 0 and video["keys"] > 0, f"{video['packets']} packets, {video['keys']} key"):
        return

    t.phase("the colors")
    vui = ffprobe_colors(path, codec)
    t.note("codec", codec)
    t.note("VUI", vui)
    results = {}
    for name, matrix in (("bt709", "bt709"), ("bt601", "smpte170m"), ("as the stream says", None)):
        width, height, rgb = last_picture(path, codec, matrix)
        colors = patch_colors(width, height, rgb)
        results[name] = {"error": error(colors), "colors": colors}
    t.note("picture", f"{width}x{height}")
    (t.dir / "patches.json").write_text(json.dumps({"patches": PATCHES, "vui": vui, "decoded": results}, indent=1), encoding="utf-8")
    t.artifact(t.dir / "patches.json", "each patch as drawn and as decoded three ways")
    errors = {name: r["error"] for name, r in results.items()}
    t.note("largest difference of a channel", errors)
    server_matrix = min(("bt709", "bt601"), key=lambda name: errors[name])
    t.note("the server's matrix", server_matrix)
    t.check("the patches come back as drawn with one matrix", errors[server_matrix] <= TOLERANCE, f"{server_matrix}: {errors[server_matrix]}")
    t.check("the stream says BT.709 and limited range",
            vui == {"color_range": "tv", "color_primaries": "bt709", "color_transfer": "bt709", "color_space": "bt709"}, vui)
    t.check("decoded as the stream says, the patches come back as drawn", errors["as the stream says"] <= TOLERANCE,
            errors["as the stream says"])


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", required=True, type=device_name, help=f"a configured server ({', '.join(sorted(SERVERS))})")
    ap.add_argument("--codec", choices=("h264", "hevc"), help="the codec to ask for (default: the server's setting)")
    ap.add_argument("--seconds", type=float, default=3.0, help="how long the stream is recorded (default 3)")
    args = ap.parse_args()
    if args.server not in SERVERS or not SERVERS[args.server][1] or not SERVERS[args.server][2]:
        ap.error(f"{args.server} is not a configured server with an address and SSH host")
    kind, ssh, address = SERVERS[args.server]
    with Run(f"color-probe-{args.server}-{args.codec or 'default'}") as t, Ledger(log=t.log) as owned:
        check(t, owned, args, kind, ssh, address)
    return t.finish()


if __name__ == "__main__":
    sys.exit(main())
