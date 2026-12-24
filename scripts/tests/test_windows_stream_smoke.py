"""windows_stream_smoke's reading of the server log (TEST-EXPANSION Phase 3a)."""
import pathlib
import sys
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
sys.path.insert(0, str(ROOT / "scripts" / "live"))
import windows_stream_smoke as smoke  # noqa: E402

LOG = """2026-12-13 01:57:10.000 [::ffff:100.64.0.9]:50000 connected
2026-12-13 01:57:10.100 stream 3: capture failed: E_INVALIDARG
2026-12-13 01:57:16.634 [::ffff:100.64.0.8]:59157 connected
2026-12-13 01:57:16.850 [::ffff:100.64.0.8]:59157: hello from windows-stream-smoke (windows-stream-smoke)
2026-12-13 01:57:17.947 encoder Hevc: cannot set BT.709 primaries: not implemented (0x80004001)
2026-12-13 01:57:17.947 encoder H264: cannot set limited range: wrong parameter (0x80070057)
2026-12-13 01:57:18.065 stream 1: prepared Hevc 642x392 with Intel Hardware H265 Encoder MFT at 4000000 bps
2026-12-13 01:57:24.850 [::ffff:100.64.0.8]:59157 disconnected
2026-12-13 01:57:25.000 stream 3: capture failed: E_INVALIDARG
2026-12-13 01:57:26.000 [::ffff:100.64.0.8]:591570 disconnected
"""


class ConnectionLines(unittest.TestCase):
    def test_from_this_connections_connect_to_its_disconnect(self):
        lines = smoke.connection_lines(LOG, 59157)
        self.assertTrue(lines[0].endswith(":59157 connected"))
        self.assertTrue(lines[-1].endswith(":59157 disconnected"))
        self.assertEqual(len(lines), 6)

    def test_another_port_is_not_this_connection(self):
        self.assertIsNone(smoke.connection_lines(LOG, 5915))
        self.assertEqual(len(smoke.connection_lines(LOG, 50000)), len(LOG.splitlines()))  # never disconnected: to the end

    def test_without_the_disconnect_the_slice_runs_to_the_end(self):
        lines = smoke.connection_lines(LOG.replace(":59157 disconnected", ":59157 still"), 59157)
        self.assertTrue(lines[-1].endswith(":591570 disconnected"))


class Problems(unittest.TestCase):
    def test_the_encoders_colour_notes_are_not_problems(self):
        self.assertEqual(smoke.problems(smoke.connection_lines(LOG, 59157)), [])

    def test_errors_failures_and_no_sample_are(self):
        lines = ["stream 1: capture failed: E_INVALIDARG", "encoder: Error 5", "stream 2: no sample within 5 s",
                 "thread 'x' panicked at y", "stream 1: refined: 12 frames"]
        self.assertEqual(smoke.problems(lines), lines[:4])


if __name__ == "__main__":
    unittest.main()
