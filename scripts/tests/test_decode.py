"""testlib.decode (ffmpeg) and RawClient's video frames (TEST-EXPANSION Phase 0)."""
import pathlib
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from testlib import decode  # noqa: E402
from testlib.rawclient import video_packet  # noqa: E402

W115 = ROOT / "docs/tests/w115-remaining-20261211/A-h264-resizes.h264"   # a real Windows (HD 520) stream; docs/ is not in Git


def encode(path, source, codec, frames=8):
    """A short synthetic Annex B stream made by ffmpeg."""
    encoder = {"h264": "libx264", "hevc": "libx265"}[codec]
    subprocess.run([decode.tool("ffmpeg"), "-hide_banner", "-nostdin", "-v", "error", "-f", "lavfi", "-i", source, "-frames:v", str(frames),
                    "-c:v", encoder, *(["-x265-params", "log-level=error"] if codec == "hevc" else []), "-pix_fmt", "yuv420p",
                    "-f", codec, str(path)], check=True, capture_output=True)
    return path


def has_encoder(name):
    out = subprocess.run([decode.tool("ffmpeg"), "-hide_banner", "-encoders"], capture_output=True, text=True).stdout
    return f" {name} " in out


@unittest.skipUnless(decode.available(), "ffmpeg / ffprobe are not installed")
class DecodeTests(unittest.TestCase):
    def setUp(self):
        self.dir = pathlib.Path(tempfile.mkdtemp())

    def tearDown(self):
        shutil.rmtree(self.dir, ignore_errors=True)

    @unittest.skipUnless(decode.available() and has_encoder("libx264"), "no libx264")
    def test_a_clean_h264_stream_decodes_at_its_size(self):
        path = encode(self.dir / "ok.h264", "testsrc=size=642x396:rate=30", "h264")
        result = decode.decode_annexb(path)
        self.assertTrue(result["ok"], result)
        self.assertEqual(result["frames"], 8)
        self.assertEqual(result["sizes"], [(642, 396)])
        self.assertFalse(result["isBlack"])
        self.assertEqual(result["errors"], "")

    @unittest.skipUnless(decode.available() and has_encoder("libx265"), "no libx265")
    def test_a_clean_hevc_stream_decodes_at_its_size(self):
        path = encode(self.dir / "ok.h265", "testsrc=size=642x396:rate=30", "hevc")
        result = decode.decode_annexb(path)
        self.assertTrue(result["ok"], result)
        self.assertEqual(result["sizes"], [(642, 396)])

    @unittest.skipUnless(decode.available() and has_encoder("libx264"), "no libx264")
    def test_a_black_stream_is_told(self):
        path = encode(self.dir / "black.h264", "color=c=black:size=320x240:rate=30", "h264")
        result = decode.decode_annexb(path)
        self.assertTrue(result["isBlack"], result)
        self.assertFalse(result["ok"])
        self.assertEqual(result["errors"], "")

    def test_garbage_is_not_ok(self):
        path = self.dir / "garbage.h264"
        path.write_bytes(b"\0\0\0\1" + bytes(range(256)) * 40)
        result = decode.decode_annexb(path)
        self.assertFalse(result["ok"], result)

    @unittest.skipUnless(decode.available() and has_encoder("libx264"), "no libx264")
    def test_a_frame_lost_to_damage_shows_only_in_the_count(self):
        good = encode(self.dir / "good.h264", "testsrc=size=640x384:rate=30", "h264", frames=30)
        self.assertTrue(decode.decode_annexb(good, expect_frames=30)["ok"])
        broken = bytearray(good.read_bytes())
        middle = len(broken) // 2
        broken[middle:middle + 400] = bytes(0x5A for _ in range(400))
        path = self.dir / "broken.h264"
        path.write_bytes(bytes(broken))
        result = decode.decode_annexb(path, expect_frames=30)
        self.assertLess(result["frames"], 30, result)          # ffmpeg drops it without an error of its own
        self.assertIn("of 30 frames", result["errors"])
        self.assertFalse(result["ok"])

    @unittest.skipUnless(W115.exists(), "the W-115 recording is not here")
    def test_the_w115_recording_decodes(self):
        result = decode.decode_annexb(W115)
        self.assertEqual(result["errors"], "")
        self.assertGreater(result["frames"], 0)
        self.assertTrue(result["ok"], result)


class VideoPacketTests(unittest.TestCase):
    @staticmethod
    def packet(stream=3, sequence=7, codec=2, key=True, nal_length=4, sets=(b"\x67\x42", b"\x68\xce"), nals=(b"\x65\x88\x84",)):
        body = struct.pack(">IIQBBBB", stream, sequence, 123456789, codec, 1 if key else 0, nal_length, len(sets))
        for s in sets:
            body += struct.pack(">H", len(s)) + s
        for n in nals:
            body += len(n).to_bytes(nal_length, "big") + n
        return body

    def test_a_key_frame_becomes_annex_b_with_its_parameter_sets_first(self):
        frame = video_packet(self.packet())
        self.assertEqual(frame["stream"], 3)
        self.assertEqual(frame["sequence"], 7)
        self.assertEqual(frame["captureTime"], 123456789)
        self.assertEqual(frame["codec"], "h264")
        self.assertTrue(frame["isKeyFrame"])
        self.assertEqual(frame["annexB"], b"\0\0\0\1\x67\x42" + b"\0\0\0\1\x68\xce" + b"\0\0\0\1\x65\x88\x84")

    def test_a_frame_without_parameter_sets_and_a_short_nal_length(self):
        frame = video_packet(self.packet(codec=1, key=False, nal_length=2, sets=(), nals=(b"\x02\x01\xaa", b"\x02\x01\xbb\xcc")))
        self.assertEqual(frame["codec"], "hevc")
        self.assertFalse(frame["isKeyFrame"])
        self.assertEqual(frame["annexB"], b"\0\0\0\1\x02\x01\xaa\0\0\0\1\x02\x01\xbb\xcc")

    def test_a_broken_packet_is_refused(self):
        with self.assertRaises(ValueError):
            video_packet(self.packet(codec=9))
        with self.assertRaises(ValueError):
            video_packet(self.packet(nal_length=3))
        with self.assertRaises(ValueError):
            video_packet(self.packet()[:-1])          # the last NAL unit runs past the end


if __name__ == "__main__":
    unittest.main()
