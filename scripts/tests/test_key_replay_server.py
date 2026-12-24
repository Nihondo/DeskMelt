"""Offline tests of scripts/live/key_replay_server.py (G-89 Phase 3): no server, no probe."""
import pathlib
import sys
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
sys.path.insert(0, str(ROOT / "scripts/live"))
import key_replay_server as replay  # noqa: E402


def key(code, down, modifiers=0):
    return {"key": {"keyCode": code, "isDown": down, "isRepeat": False, "modifiers": modifiers}}


WINDOWS = {"client": "windows", "row": "minus", "context": {"server": "macOS", "layoutIsJis": True},
           "observed": {"presses": {"27": 1}, "sequence": [{"keyCode": 27, "mods": []}]},
           "events": [{"t": 0.0, "in": {}, "did": {"reserved": False, "swallow": True, "out": [key(27, True)]}},
                      {"t": 0.15, "in": {}, "did": {"reserved": False, "swallow": True, "out": [key(27, False)]}}]}
ANDROID = {"client": "android", "row": "henkan", "context": {"server": "macOS"},
           "observed": {"presses": {"104": 1}, "sequence": [{"keyCode": 104, "mods": []}]},
           "events": [{"t": 0.0, "in": {}, "did": {"calls": [{"call": "stageShortcut"},
                                                             {"call": "hardwareKey", "keyboardType": 42, "sent": True, "out": [key(256, True)]}],
                                                   "handled": True}},
                      {"t": 0.0, "in": {}, "did": {"calls": [{"call": "localIme", "composing": False, "remote": True}], "handled": False}},
                      {"t": 0.13, "in": {}, "did": {"calls": [{"call": "hardwareKey", "keyboardType": 42, "sent": True,
                                                               "out": [key(256, False)]}], "handled": True}}]}


class KeyReplayServerTests(unittest.TestCase):
    def test_what_each_client_sent_is_taken_in_order(self):
        self.assertEqual(replay.sent_events(WINDOWS), [(0.0, key(27, True)), (0.15, key(27, False))])
        self.assertEqual(replay.sent_events(ANDROID), [(0.0, key(256, True)), (0.13, key(256, False))])
        ipad = {"client": "ipad", "events": [{"t": 0.0, "in": {"phase": "began"}, "did": {"handled": True, "out": [key(0, True)]}},
                                             {"t": 0.5, "in": {"phase": "repeat"}, "did": {"handled": False, "out": []}}]}
        self.assertEqual(replay.sent_events(ipad), [(0.0, key(0, True))])

    def test_the_keyboard_type_is_the_one_the_client_told(self):
        self.assertEqual(replay.keyboard_type(ANDROID), 42)
        self.assertEqual(replay.keyboard_type(WINDOWS), 42)
        self.assertEqual(replay.keyboard_type(dict(WINDOWS, context={"server": "macOS", "layoutIsJis": False})), 40)
        self.assertIsNone(replay.keyboard_type(dict(WINDOWS, context={"server": "macOS"})))
        self.assertEqual(replay.keyboard_type({"client": "ipad", "context": {"server": "macOS", "keyboardType": 42}, "events": []}), 42)

    def test_a_row_starts_from_its_input_source(self):
        self.assertEqual(replay.start_source({"probe": {"kind": "ime", "pre": "kana"}}), "japanese")
        self.assertEqual(replay.start_source({"probe": {"kind": "ime", "pre": "eisu"}}), "abc")
        self.assertEqual(replay.start_source(None), "abc")

    def test_only_recordings_of_the_servers_platform_with_what_was_sent_are_chosen(self):
        logger = dict(WINDOWS, events=[{"t": 0.0, "in": {}}])          # made from a key logger: what was sent is unknown
        windows_server = dict(WINDOWS, context={"server": "windows"})
        recordings = [("a", WINDOWS), ("b", ANDROID), ("c", logger), ("d", windows_server)]
        self.assertEqual([name for name, _ in replay.select(recordings, "macOS")], ["a", "b"])
        self.assertEqual([name for name, _ in replay.select(recordings, "macOS", {"android"})], ["b"])
        self.assertEqual([name for name, _ in replay.select(recordings, "macOS", rows={"minus"})], ["a"])
        self.assertEqual([name for name, _ in replay.select(recordings, "windows")], ["d"])

    def test_a_difference_in_presses_repeats_or_order_is_found(self):
        same = {"presses": {"27": 1}, "sequence": [{"keyCode": 27, "mods": []}]}
        self.assertEqual(replay.differences(same, dict(same, by="replay")), [])
        self.assertEqual(len(replay.differences(same, {"presses": {"27": 2}, "sequence": same["sequence"]})), 1)
        self.assertEqual(len(replay.differences(same, dict(same, repeats={"27": 3}))), 1)
        self.assertEqual(len(replay.differences(same, dict(same, sequence=[{"keyCode": 27, "mods": ["shift"]}]))), 1)
        # An observer that reported no order is compared by its counts alone, and a null field is an empty one.
        self.assertEqual(replay.differences({"presses": {"27": 1}, "repeats": None}, same), [])

    def test_the_recorded_pace_is_kept_but_long_pauses_are_shortened(self):
        sent, pauses = [], []

        class Raw:
            def send(self, name, value):
                sent.append((name, value))
        replay.replay(Raw(), 7, [(0.0, key(1, True)), (0.1, key(1, False)), (9.0, key(2, True)), (9.0, key(2, False))], sleep=pauses.append)
        self.assertEqual([value["event"] for _, value in sent], [key(1, True), key(1, False), key(2, True), key(2, False)])
        self.assertEqual({value["streamID"] for _, value in sent}, {7})
        self.assertEqual([round(p, 3) for p in pauses], [0.1, replay.LONGEST_GAP, replay.SHORTEST_GAP])

    def test_the_repositorys_recordings_have_something_to_replay_into_a_mac_server(self):
        chosen = replay.select(replay.load_recordings(), "macOS")
        self.assertGreaterEqual(len(chosen), 75)
        for name, recording in chosen:
            self.assertTrue(replay.sent_events(recording) or not recording["observed"]["presses"], name)


if __name__ == "__main__":
    unittest.main()
