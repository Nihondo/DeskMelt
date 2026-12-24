"""Decoding a recorded stream with ffmpeg, a decoder that does not depend on any DeskMelt client (TEST-EXPANSION Phase 0).

    from testlib.decode import decode_annexb
    result = decode_annexb(path)                      # path: an Annex B .h264 / .h265 (RawClient.save_video)
    result["errors"], result["frames"], result["sizes"], result["isBlack"]

What a clean decode by ffmpeg shows is that the stream is well formed; it does not show that a client's own decoder
(VideoToolbox, Media Foundation, MediaCodec) takes it (W-115's note): those are checked separately.
Only the standard library and the `ffmpeg` / `ffprobe` binaries (Homebrew: /opt/homebrew/bin)."""
import pathlib
import re
import shutil
import subprocess

FORMATS = {".h264": "h264", ".264": "h264", ".h265": "hevc", ".265": "hevc", ".hevc": "hevc"}
# Limited-range luma: black is 16. A frame whose average luma stays below this is taken for black.
BLACK_LUMA = 20.0
YAVG = re.compile(r"lavfi\.signalstats\.YAVG=([\d.]+)")


def tool(name):
    """The path of ffmpeg / ffprobe, or None."""
    return shutil.which(name) or next((p for p in (f"/opt/homebrew/bin/{name}", f"/usr/local/bin/{name}") if pathlib.Path(p).exists()), None)


def available():
    return bool(tool("ffmpeg") and tool("ffprobe"))


def _format(path, codec):
    if codec:
        return {"h264": "h264", "hevc": "hevc", "h265": "hevc"}[codec]
    return FORMATS.get(pathlib.Path(path).suffix.lower())


def decode_annexb(path, codec=None, expect_frames=None, timeout=120):
    """Decodes every frame of an Annex B file. `expect_frames`: how many frames were recorded (RawClient's packets); ffmpeg
    drops a damaged frame without a word, so a missing one shows only in the count. Returns a dict:
    errors   ffmpeg's error output, and a count that does not match ("" when clean),
    frames   the number of frames decoded,
    sizes    the picture sizes in order, without repeats ([(w, h), ...]; the SPS cropping applied, as a client shows them),
    luma     the average luma of each frame (limited range, black is 16),
    isBlack  True when there are frames and every one is black (BLACK_LUMA),
    ok       no errors and at least one frame that is not black."""
    path = pathlib.Path(path)
    if not available():
        raise RuntimeError("ffmpeg / ffprobe are not installed")
    fmt = _format(path, codec)
    source = (["-f", fmt] if fmt else []) + ["-i", str(path)]
    probe = subprocess.run([tool("ffprobe"), "-v", "error", *(["-f", fmt] if fmt else []), "-select_streams", "v:0",
                            "-show_entries", "frame=width,height", "-of", "csv=p=0", str(path)],
                           capture_output=True, text=True, timeout=timeout)
    sizes, frames = [], 0
    for line in probe.stdout.split():
        parts = line.split(",")
        if len(parts) < 2 or not parts[0].isdigit() or not parts[1].isdigit():
            continue
        size = (int(parts[0]), int(parts[1]))
        frames += 1
        if not sizes or sizes[-1] != size:
            sizes.append(size)
    # One decode for the errors (-v error), one with the per-frame luma printed (signalstats + metadata at info level).
    decoded = subprocess.run([tool("ffmpeg"), "-hide_banner", "-nostdin", "-v", "error", *source, "-f", "null", "-"],
                             capture_output=True, text=True, timeout=timeout)
    errors = "\n".join(line for line in (decoded.stderr.strip(), probe.stderr.strip()) if line)
    if decoded.returncode != 0 and not errors:
        errors = f"ffmpeg exited with {decoded.returncode}"
    if expect_frames is not None and frames != expect_frames:
        errors = "\n".join(line for line in (errors, f"decoded {frames} of {expect_frames} frames") if line)
    stats = subprocess.run([tool("ffmpeg"), "-hide_banner", "-nostdin", "-v", "info", *source,
                            "-vf", "signalstats,metadata=mode=print:key=lavfi.signalstats.YAVG", "-f", "null", "-"],
                           capture_output=True, text=True, timeout=timeout)
    luma = [float(m.group(1)) for m in YAVG.finditer(stats.stderr)]
    is_black = bool(luma) and max(luma) < BLACK_LUMA
    return {"path": str(path), "errors": errors, "frames": frames, "sizes": sizes, "luma": luma, "isBlack": is_black,
            "ok": not errors and frames > 0 and bool(luma) and not is_black}
