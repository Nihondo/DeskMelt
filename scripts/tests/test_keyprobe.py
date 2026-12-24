"""The harness side of the Key Probe (scripts/testlib/keyprobe.py): reading while the probe rewrites, numbered commands with an ack,
settling, the probe's self-report. A fake probe keeps its files in memory; nothing here touches a machine."""
import json
import pathlib
import sys
import threading
import time
import unittest

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from testlib.keyprobe import KeyProbe, ProbeError, parse_events  # noqa: E402

MAC_READY = {
    "platform": "macos", "undo": True, "richText": False,
    "typingAids": {"quote": False, "dash": False, "replacement": False, "spelling": False, "spellcheck": False, "grammar": False,
                   "links": False, "data": False, "completion": False, "smartInsertDelete": False, "inlinePredictionOff": True},
    "globalDefaults": {"NSAutomaticCapitalizationEnabled": False},
    "sources": [{"id": "com.apple.keylayout.ABC", "mode": "abc"}, {"id": "com.apple.inputmethod.Kotoeri.RomajiTyping.Japanese", "mode": "japanese"}],
}


class FakeProbe(KeyProbe):
    """Files in a dict; `acks` says how a command is answered."""
    platform = "fake"

    def __init__(self):
        super().__init__("fake")
        self.files = {}
        self.written = []
        self.auto_ack = True

    def _read(self, name):
        return self.files.get(name, "")

    def _write(self, name, text):
        self.written.append(name)
        self.files[name] = text
        if self.auto_ack and name.startswith("cmd-"):
            number = int(name[4:8])
            status = json.loads(self.files.get("status.json", '{"ack": 0}'))
            status["ack"] = number
            self.files["status.json"] = json.dumps(status)

    def start(self):
        pass

    def stop(self):
        pass


class ReadingTests(unittest.TestCase):
    def test_a_partly_written_or_missing_file_is_not_a_status(self):
        probe = FakeProbe()
        self.assertIsNone(probe.read_json("status.json"))
        probe.files["status.json"] = '{"text": "ab'
        self.assertIsNone(probe.read_json("status.json"))
        probe.files["status.json"] = '{"text": "ab", "ack": 0}'
        self.assertEqual(probe.read_json("status.json")["text"], "ab")

    def test_status_waits_until_the_file_is_complete(self):
        probe = FakeProbe()
        probe.files["status.json"] = "{"
        threading.Timer(0.3, lambda: probe.files.__setitem__("status.json", '{"text": "x", "ack": 0}')).start()
        self.assertEqual(probe.status(timeout=3)["text"], "x")

    def test_events_after_a_seq_and_a_cut_off_last_line(self):
        text = '{"seq": 1, "kind": "key"}\n{"seq": 2, "kind": "text"}\n{"seq": 3, "kin'
        self.assertEqual([e["seq"] for e in parse_events(text)], [1, 2])
        self.assertEqual([e["seq"] for e in parse_events(text, since=1)], [2])
        self.assertEqual(parse_events(""), [])


class CommandTests(unittest.TestCase):
    def test_commands_are_numbered_and_wait_for_their_ack(self):
        probe = FakeProbe()
        probe.files["status.json"] = '{"ack": 0}'
        self.assertEqual(probe.command("clear"), 1)
        self.assertEqual(probe.command("source", mode="abc"), 2)
        self.assertEqual(probe.written, ["cmd-0001.json", "cmd-0002.json"])
        self.assertEqual(json.loads(probe.files["cmd-0002.json"]), {"cmd": "source", "mode": "abc"})

    def test_a_command_that_is_not_answered_is_an_error_not_a_pause(self):
        probe = FakeProbe()
        probe.auto_ack = False
        probe.files["status.json"] = '{"ack": 0}'
        with self.assertRaises(TimeoutError):
            probe.command("clear", timeout=0.4)

    def test_a_slow_ack_is_waited_for(self):
        probe = FakeProbe()
        probe.auto_ack = False
        probe.files["status.json"] = '{"ack": 0}'
        threading.Timer(0.4, lambda: probe.files.__setitem__("status.json", '{"ack": 1}')).start()
        self.assertEqual(probe.command("clear", timeout=3), 1)

    def test_stop_does_not_wait_for_an_ack(self):
        probe = FakeProbe()
        probe.auto_ack = False
        probe.files["status.json"] = '{"ack": 0}'
        self.assertEqual(probe.command("stop"), 1)


class SettleTests(unittest.TestCase):
    def test_settle_returns_after_a_quiet_time(self):
        probe = FakeProbe()
        probe.files["events.jsonl"] = '{"seq": 1}\n'

        def more():
            for seq in (2, 3, 4):
                time.sleep(0.15)
                probe.files["events.jsonl"] += json.dumps({"seq": seq}) + "\n"
        threading.Thread(target=more).start()
        started = time.monotonic()
        self.assertEqual(probe.settle(quiet=0.3, timeout=5), 4)
        self.assertGreaterEqual(time.monotonic() - started, 0.7)

    def test_settle_gives_up_when_events_keep_coming(self):
        probe = FakeProbe()
        stop = threading.Event()

        def endless():
            seq = 0
            while not stop.is_set():
                seq += 1
                probe.files["events.jsonl"] = "".join(json.dumps({"seq": i}) + "\n" for i in range(1, seq + 1))
                time.sleep(0.05)
        thread = threading.Thread(target=endless)
        thread.start()
        try:
            with self.assertRaises(TimeoutError):
                probe.settle(quiet=0.5, timeout=1.0)
        finally:
            stop.set()
            thread.join()


class SelfReportTests(unittest.TestCase):
    def fit(self, ready):
        probe = FakeProbe()
        probe.ready = ready
        return probe

    def test_a_mac_probe_with_everything_off_is_fit(self):
        self.assertEqual(self.fit(MAC_READY).problems(), [])

    def test_a_typing_aid_that_is_on_is_named(self):
        ready = json.loads(json.dumps(MAC_READY))
        ready["typingAids"]["quote"] = True
        ready["globalDefaults"]["NSAutomaticCapitalizationEnabled"] = True
        problems = self.fit(ready).problems()
        self.assertTrue(any("quote" in p for p in problems), problems)
        self.assertTrue(any("NSAutomaticCapitalizationEnabled" in p for p in problems), problems)
        with self.assertRaises(ProbeError):
            self.fit(ready).require_fit()

    def test_inline_prediction_must_be_off(self):
        ready = json.loads(json.dumps(MAC_READY))
        ready["typingAids"]["inlinePredictionOff"] = False
        self.assertTrue(any("inlinePredictionOff" in p for p in self.fit(ready).problems()))

    def test_a_missing_input_source_is_named(self):
        ready = json.loads(json.dumps(MAC_READY))
        ready["sources"] = [{"id": "com.apple.keylayout.ABC", "mode": "abc"}]
        self.assertTrue(any("japanese" in p for p in self.fit(ready).problems()))

    def test_a_windows_probe_needs_richedit_and_undo(self):
        self.assertEqual(self.fit({"platform": "windows", "undo": True, "richText": False, "control": "RICHEDIT50W"}).problems(), [])
        self.assertTrue(self.fit({"platform": "windows", "undo": True, "richText": False, "control": "EDIT"}).problems())
        self.assertIn("undo is off", self.fit({"platform": "windows", "undo": False, "control": "RICHEDIT50W"}).problems())

    def test_a_probe_that_could_not_start_raises_what_it_said(self):
        probe = FakeProbe()
        probe.files["error.txt"] = "Add-Type : cannot compile"
        with self.assertRaises(ProbeError) as raised:
            probe.wait_ready(timeout=2)
        self.assertIn("cannot compile", str(raised.exception))


if __name__ == "__main__":
    unittest.main()
