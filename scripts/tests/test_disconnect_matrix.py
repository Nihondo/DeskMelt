"""disconnect_matrix_check's reading of the servers' logs (TEST-EXPANSION Phase 2a). The lines are shaped like real ones."""
import pathlib
import sys
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
sys.path.insert(0, str(ROOT / "scripts" / "live"))
import disconnect_matrix_check as matrix  # noqa: E402

MAC = [
    "2026-12-13 02:02:02.198 [session] client disconnected: closed",
    "2026-12-13 02:02:06.429 [session] client connected from 100.64.0.8:59359",
    "2026-12-13 02:02:06.548 [session] client connected from 100.64.0.8:59360",
    "2026-12-13 02:02:07.586 [session] stream 1 started: DeskMelt Key Probe",
    "2026-12-13 02:02:10.678 [session] client disconnected: (Network.NWError 54 - Connection reset by peer)",
]
WIN = [
    "2026-12-13 02:02:41.567 [::ffff:100.64.0.8]:59377 connected",
    "2026-12-13 02:02:41.644 [::ffff:100.64.0.8]:59378 connected",
    "2026-12-13 02:02:42.745 encoder Hevc: cannot set BT.709 primaries: not implemented (0x80004001)",
    "2026-12-13 02:02:42.864 stream 1: prepared Hevc 642x392",
    "2026-12-13 02:02:46.043 [::ffff:100.64.0.8]:593780 disconnected",
    "2026-12-13 02:02:46.043 [::ffff:100.64.0.8]:59378 disconnected: forcibly closed by the remote host (os error 10054)",
]


class Disconnect(unittest.TestCase):
    def test_mac_the_first_disconnect_after_the_connect(self):
        self.assertEqual(matrix.disconnect_line(MAC, 59360, "mac"), MAC[4])
        self.assertIsNone(matrix.disconnect_line(MAC[:4], 59360, "mac"))
        self.assertIsNone(matrix.disconnect_line(MAC, 5936, "mac"), "a port is matched whole")

    def test_windows_by_port_with_or_without_a_reason(self):
        self.assertEqual(matrix.disconnect_line(WIN, 59378, "win"), WIN[5])
        self.assertEqual(matrix.disconnect_line(WIN, 593780, "win"), None, "never connected")
        self.assertIsNone(matrix.disconnect_line(WIN, 59377, "win"))
        self.assertTrue(matrix.is_windows_disconnect(WIN[4], 593780))
        self.assertFalse(matrix.is_windows_disconnect(WIN[4], 59378))


class Problems(unittest.TestCase):
    def test_disconnect_reasons_and_the_encoders_notes_are_not_problems(self):
        self.assertEqual(matrix.problems(MAC, 59360, "mac"), [])
        self.assertEqual(matrix.problems(WIN, 59378, "win"), [])

    def test_faults_after_the_connect_are(self):
        fault = "2026-12-13 02:02:15.000 stream 1: no sample within 5 s of capturable time"
        failed = "2026-12-13 02:02:15.100 stream 1: capture failed: E_INVALIDARG"
        self.assertEqual(matrix.problems(MAC + [fault], 59360, "mac"), [fault])
        self.assertEqual(matrix.problems(WIN + [failed], 59378, "win"), [failed])

    def test_faults_before_the_connect_are_not_this_connections(self):
        failed = "2026-12-13 02:02:40.000 stream 9: capture failed: E_INVALIDARG"
        self.assertEqual(matrix.problems([failed] + WIN, 59378, "win"), [])

    def test_an_upload_cut_by_the_disconnect_is_not_a_problem_but_another_failure_is(self):
        cut = "2026-12-13 02:03:00.000 transfer 1181314353 failed: The connection ended. (512 KiB in 0.1 s)"
        other = "2026-12-13 02:03:00.000 transfer 7 failed: the disk is full"
        self.assertEqual(matrix.problems(WIN + [cut, other], 59378, "win"), [other])


class Transfers(unittest.TestCase):
    def test_staging_entries_by_prefix(self):
        names = {"1181314353-412AB137", "11813143-0001", "shots/688889-731DB63C", "screenshot-688889-1765590000"}
        self.assertEqual(matrix.staged_name(names, "mac", "1181314353-"), "1181314353-412AB137")
        self.assertIsNone(matrix.staged_name(names, "mac", "118131435-"), "an ID is matched up to its dash")
        self.assertEqual(matrix.staged_name(names, "mac", matrix.picture_prefix("mac", 688889)), "shots/688889-731DB63C")
        self.assertEqual(matrix.staged_name(names, "win", matrix.picture_prefix("win", 688889)), "screenshot-688889-1765590000")

    def test_the_windows_line_of_a_transfers_end(self):
        lines = ["2026-12-13 02:03:00.000 offered transfer 12 : 1 items, 8 bytes",
                 "2026-12-13 02:03:01.000 transfer 2147483650 ended: Cancelled",
                 "2026-12-13 02:03:01.000 transfer 12 failed: The connection ended."]
        self.assertEqual(matrix.transfer_end_line(lines, 2147483650), lines[1])
        self.assertEqual(matrix.transfer_end_line(lines, 12), lines[2])
        self.assertIsNone(matrix.transfer_end_line(lines, 1))


if __name__ == "__main__":
    unittest.main()
