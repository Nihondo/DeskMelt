"""g56_windows_client_cli_check's reading of the Windows client's log (W-121, TEST-EXPANSION 4c)."""
import pathlib
import sys
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
sys.path.insert(0, str(ROOT / "scripts" / "live"))
import g56_windows_client_cli_check as g56  # noqa: E402

TITLE = "DM-KEYPROBE-g56120000"
LOG = f"""2026-12-13 12:00:00.000 stream 1: 3.0 fps, 0.01 Mbps, latency Some(20.0) ms
2026-12-13 12:00:01.000 opening DeskMelt Key Probe — {TITLE}
2026-12-13 12:00:01.200 window 5 of connection 1 opened for stream 2
2026-12-13 12:00:01.300 stream 2: decoder Microsoft H264 Video Decoder MFT
2026-12-13 12:00:01.310 stream 2 asks for a key frame: the stream started
2026-12-13 12:00:01.500 stream 2: first picture 1280x784, window 1280x784
2026-12-13 12:00:01.600 stream 1: 2.0 fps, 0.01 Mbps, latency Some(20.0) ms
2026-12-13 12:00:02.500 stream 2: 6.1 fps, 0.05 Mbps, latency Some(31.0) ms
2026-12-13 12:00:03.500 stream 12: cannot decode: something else's stream
2026-12-13 12:00:04.500 stream 2: 4.0 fps, 0.03 Mbps, latency None ms
"""


class DecodeReport(unittest.TestCase):
    def test_the_opened_streams_lines_are_read(self):
        r = g56.decode_report(LOG, TITLE)
        self.assertEqual(r["stream"], 2)
        self.assertEqual(r["decoder"], "Microsoft H264 Video Decoder MFT")
        self.assertEqual(r["firstPicture"], (1280, 784, 1280, 784))
        self.assertEqual(r["fps"], [6.1, 4.0])
        self.assertEqual(r["keyRequests"], 1)
        self.assertEqual(r["errors"], [])

    def test_another_streams_lines_do_not_count(self):
        r = g56.decode_report(LOG, TITLE)
        self.assertNotIn(2.0, r["fps"])
        self.assertNotIn(3.0, r["fps"])

    def test_an_error_of_the_stream_is_reported(self):
        r = g56.decode_report(LOG + "2026-12-13 12:00:05.000 stream 2 cannot decode: 0xC00D36B5\n", TITLE)
        self.assertEqual(len(r["errors"]), 1)

    def test_without_the_opening_line_there_is_no_report(self):
        self.assertIsNone(g56.decode_report(LOG, "DM-KEYPROBE-other"))

    def test_an_open_by_part_of_the_app_or_title_is_found_as_the_client_chooses(self):
        # Codex R9: `--open` matches a part of the app's name or the title, case ignored.
        self.assertIsNotNone(g56.decode_report(LOG, TITLE))
        for wanted in ("DeskMelt", "deskmelt key", TITLE[-5:], TITLE.lower()):
            self.assertEqual(g56.decode_report(LOG, wanted)["stream"], 2, wanted)
        self.assertIsNone(g56.decode_report(LOG, "Notepad"))

    def test_an_open_without_a_stream(self):
        text = f"2026-12-13 12:00:01.000 opening DeskMelt Key Probe — {TITLE}\n2026-12-13 12:00:02.000 cannot open a window for stream 3: x\n"
        r = g56.decode_report(text, TITLE)
        self.assertIsNone(r["stream"])
        self.assertIsNone(r["firstPicture"])


if __name__ == "__main__":
    unittest.main()
