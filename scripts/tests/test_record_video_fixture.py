"""record_video_fixture's file format and cases.json (TEST-EXPANSION Phase 1b)."""
import json
import pathlib
import sys
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
sys.path.insert(0, str(ROOT / "scripts" / "live"))
import record_video_fixture as fixture  # noqa: E402


class Frames(unittest.TestCase):
    def test_payloads_round_trip_with_a_big_endian_length_before_each(self):
        payloads = [b"\x00" * 20 + b"key", b"", b"delta" * 100]
        data = fixture.frames_file(payloads)
        self.assertEqual(data[:4], (23).to_bytes(4, "big"))
        self.assertEqual(fixture.read_frames(data), payloads)

    def test_the_committed_fixtures_read_whole(self):
        directory = ROOT / "Packages/DeskMeltKit/Tests/Fixtures/video-windows"
        cases = json.loads((directory / "cases.json").read_text(encoding="utf-8"))["cases"]
        for case in cases:
            frames = fixture.read_frames((directory / case["file"]).read_bytes())
            self.assertEqual(len(frames), case["frames"], case["file"])


class Cases(unittest.TestCase):
    def test_an_entry_of_the_same_file_is_replaced_and_the_list_stays_sorted(self):
        with tempfile.TemporaryDirectory() as folder:
            path = pathlib.Path(folder) / "cases.json"
            fixture.update_cases(path, {"file": "b.frames", "width": 1})
            fixture.update_cases(path, {"file": "a.frames", "width": 2})
            fixture.update_cases(path, {"file": "b.frames", "width": 3})
            cases = json.loads(path.read_text(encoding="utf-8"))["cases"]
            self.assertEqual([(c["file"], c["width"]) for c in cases], [("a.frames", 2), ("b.frames", 3)])


if __name__ == "__main__":
    unittest.main()
