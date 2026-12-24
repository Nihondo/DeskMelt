"""testlib.android's reading of the device's text, and the UNMET outcome of a Run (TEST-EXPANSION Phase 4a)."""
import io
import json
import pathlib
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from testlib import Run  # noqa: E402
from testlib.android import Android, judge_stream, lookup_failed, matching, parse_nodes, parse_status  # noqa: E402

# A line as `logcat -s DeskMelt:I` prints it, taken from a REDMI run (2026-11-21), the server's name made generic.
LINE = ("12-13 11:40:02.123  4321  4400 I DeskMelt: state=connected server=mac-vm(macOS) windows=3 apps=22 virtualPad=false "
        "stream=[Hevc 640x392 pt] frames=437 key=8 fps=6.5 mbps=0.02 decoder=c2.qti.hevc.decoder surface=true queued=2002 "
        "rendered=1999 firstPictureMs=405 resets=1 keyReq=12 idleFlush=9 decodeMs=28.5/312.3 audio=[Opus 48000 Hz 2 ch, 960 "
        "frames/packet] Shared, LowLatency packets=16884 lost=0 error=ウィンドウが閉じられました。 cursorRev=10")

DUMP = """<?xml version='1.0' encoding='UTF-8' standalone='yes' ?><hierarchy rotation="0">
<node index="0" text="" content-desc="" clickable="false" enabled="true" bounds="[0,0][1200,1920]">
<node index="1" text="mac-vm" content-desc="" clickable="true" enabled="true" bounds="[40,200][560,280]" />
<node index="2" text="DM-KEYPROBE-asm114002" content-desc="" clickable="true" enabled="true" bounds="[600,300][1160,380]" />
<node index="3" text="" content-desc="設定" clickable="true" enabled="true" bounds="[1100,40][1180,120]" />
</node></hierarchy>"""


def state(**fields):
    base = {"state": "connected", "server": "mac-vm(macOS)", "stream": "Hevc 640x392 pt", "decoder": "c2.qti.hevc.decoder",
            "frames": 0, "rendered": 0, "resets": 0}
    return base | fields


class Status(unittest.TestCase):
    def test_a_state_line_is_read(self):
        s = parse_status(LINE)
        self.assertEqual(s["state"], "connected")
        self.assertEqual(s["server"], "mac-vm(macOS)")
        self.assertEqual(s["stream"], "Hevc 640x392 pt")
        self.assertEqual((s["frames"], s["rendered"], s["resets"], s["key"]), (437, 1999, 1, 8))
        self.assertEqual(s["decoder"], "c2.qti.hevc.decoder")

    def test_states_with_spaces(self):
        self.assertEqual(parse_status("I DeskMelt: state=reconnecting (attempt 2) server=x(macOS)")["state"], "reconnecting (attempt 2)")
        self.assertEqual(parse_status("I DeskMelt: state=failed: failed to lookup address information: x")["state"],
                         "failed: failed to lookup address information: x")
        self.assertEqual(parse_status("I DeskMelt: state=closed"), {"state": "closed"})

    def test_other_lines_are_not_states(self):
        self.assertIsNone(parse_status("I DeskMelt: opening window #12 of Key Probe"))
        self.assertIsNone(parse_status("--------- beginning of main"))

    def test_the_first_value_of_a_key_counts(self):
        self.assertEqual(parse_status("state=connected frames=3 decoder=a frames=9")["frames"], 3)

    def test_a_lookup_failure_is_a_missing_prerequisite(self):
        self.assertTrue(lookup_failed(["x", "I DeskMelt: state=failed: failed to lookup address information: nodename"]))
        self.assertFalse(lookup_failed([LINE]))


class Nodes(unittest.TestCase):
    def test_a_dump_is_read(self):
        nodes = parse_nodes(DUMP)
        self.assertEqual(len(nodes), 4)
        self.assertEqual(nodes[1]["bounds"], (40, 200, 560, 280))
        self.assertTrue(nodes[1]["clickable"])

    def test_text_and_description_match(self):
        nodes = parse_nodes(DUMP)
        self.assertEqual([n["text"] for n in matching(nodes, r"^mac-vm$")], ["mac-vm"])
        self.assertEqual(len(matching(nodes, "設定")), 1)
        self.assertEqual(matching(nodes, r"^mac$"), [])


class Judge(unittest.TestCase):
    def verdict(self, before, during):
        return {name: ok for name, ok, _ in judge_stream(before, during)}

    def test_a_stream_that_renders_passes(self):
        before = state(frames=100, rendered=90, resets=1, stream=None, decoder="null")
        during = [state(frames=100 + n, rendered=90 + n, resets=1) for n in (1, 5, 20)]
        self.assertTrue(all(self.verdict(before, during).values()), judge_stream(before, during))

    def test_the_counters_start_at_zero_without_a_line_before(self):
        self.assertTrue(all(self.verdict(None, [state(frames=12, rendered=10)]).values()))

    def test_too_few_pictures_fail(self):
        v = self.verdict(None, [state(frames=4, rendered=3)])
        self.assertFalse(v["pictures are rendered and keep coming"])
        self.assertTrue(v["frames arrive"])

    def test_a_reset_or_an_error_fails(self):
        v = self.verdict(state(resets=1), [state(frames=20, rendered=20, resets=2, decoderError="ErrorUnknown")])
        self.assertFalse(v["the decoder is not reset"])
        self.assertFalse(v["no decoder error"])

    def test_a_reconnect_fails_and_no_decoder_fails(self):
        v = self.verdict(None, [state(frames=20, rendered=20), state(state="reconnecting (attempt 1)"), state(decoder="null")])
        self.assertFalse(v["the client stays connected"])
        self.assertFalse(v["a decoder runs"])

    def test_nothing_after_the_tap_fails(self):
        v = self.verdict(state(), [])
        self.assertFalse(v["the client stays connected"])
        self.assertFalse(v["a stream is shown"])
        self.assertFalse(v["frames arrive"])


class Unmet(unittest.TestCase):
    def test_an_unmet_prerequisite_is_neither_pass_nor_fail(self):
        with tempfile.TemporaryDirectory() as root, redirect_stdout(io.StringIO()) as out:
            with Run("unmet-probe", root=root) as t:
                t.check("something before", True)
                t.unmet("the device is not on adb")
            code = t.finish()
            result = json.loads((t.dir / "RESULT.json").read_text(encoding="utf-8"))
        self.assertEqual(code, 2)
        self.assertEqual(result["status"], "UNMET")
        self.assertEqual(result["unmet"], "the device is not on adb")
        self.assertIn("prerequisite not met", out.getvalue())

    def test_without_it_a_run_passes_or_fails_as_before(self):
        with tempfile.TemporaryDirectory() as root, redirect_stdout(io.StringIO()):
            with Run("pass-probe", root=root) as t:
                t.check("ok", True)
            self.assertEqual(t.finish(), 0)
            with Run("fail-probe", root=root) as t:
                t.check("not ok", False)
            self.assertEqual(t.finish(), 1)



class DeviceLog(unittest.TestCase):
    def test_the_log_is_read_from_the_mark_and_never_cleared(self):
        # Codex R4: `logcat -c` cleared other apps' and other tests' lines on the device.
        calls = []

        class Fake(Android):
            def adb(self, *args, **_kwargs):
                calls.append(args)
                return "12-14 10:00:00.000" if args[0] == "shell" else LINE

        device = Fake("serial")
        self.assertEqual(device.status_lines(), [LINE])
        device.mark_log()
        device.status_lines()
        self.assertEqual(calls[-1], ("logcat", "-d", "-T", "12-14 10:00:00.000", "-s", "DeskMelt:I"))
        self.assertFalse(any(call[:2] == ("logcat", "-c") for call in calls))


if __name__ == "__main__":
    unittest.main()
