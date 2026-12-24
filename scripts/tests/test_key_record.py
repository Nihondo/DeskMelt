import copy
import json
import pathlib
import sys
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
import key_record  # noqa: E402

LOG = """started; keyboardDelay=1 (repeat delay step 0-3); layouts=4110411:ja-JP,4090409:en-US
      15 LL  DOWN vk=0x7C scan=0x64 hkl=4090409 flags=0x10
      16 RAW DOWN make=0x64 vk=0x7C msg=0x100 e0=False e1=False dev=1
   10380 LL  UP   vk=0xFF scan=0x72 hkl=4090409 flags=0x80
   10895 LL  UP   vk=0xFF scan=0x72 hkl=4090409 flags=0x80
   11000 LL  SDWN vk=0x41 scan=0x1E hkl=4090409 flags=0x20
   20000 LL  DOWN vk=0x41 scan=0x1E hkl=4090409 flags=0x00
"""

CONTEXT = {"server": "macOS", "layoutIsJis": True}


def recording(**overrides):
    arguments = dict(from_ms=0, to_ms=12000, row="kana_apple_held", machine="pc", os_name="Windows 11", keyboard="Comet",
                     recorded_at="2026-12-06", context=CONTEXT, source="test", observed={"by": "probe", "presses": {"104": 1}})
    arguments.update(overrides)
    return key_record.windows_recording(LOG, **arguments)


class KeyRecordTests(unittest.TestCase):
    def test_the_low_level_hook_lines_are_read_and_the_raw_input_ones_left(self):
        events = key_record.parse_keys_log(LOG)
        self.assertEqual([ms for ms, _, _ in events], [15, 10380, 10895, 11000, 20000])
        self.assertEqual(events[1][1], {"vk": 0xFF, "scan": 0x72, "flags": 0x80, "message": "keyUp"})
        self.assertEqual(events[3][1]["message"], "sysKeyDown")

    def test_a_recording_takes_the_events_of_its_time_without_the_injected_ones(self):
        made = recording()
        self.assertEqual([event["t"] for event in made["events"]], [0.0, 0.515, 0.62])
        self.assertEqual(made["context"]["osKeyboardLayouts"], ["4090409"])
        self.assertEqual(made["context"]["layoutIsJis"], True)
        self.assertEqual(key_record.validate(made), [])
        self.assertEqual(len(recording(keep_injected=True)["events"]), 4)

    def test_a_time_without_events_is_refused(self):
        with self.assertRaises(ValueError):
            recording(from_ms=12000, to_ms=19000)

    def test_an_unknown_message_is_refused(self):
        with self.assertRaises(ValueError):
            key_record.parse_keys_log("   5 LL  XX vk=0x41 scan=0x1E hkl=4090409 flags=0x00")

    def test_validate_finds_what_a_replay_cannot_use(self):
        made = recording()
        bad = copy.deepcopy(made)
        bad["events"].reverse()
        self.assertIn("the events are not in time order", key_record.validate(bad))
        bad = copy.deepcopy(made)
        del bad["observed"]
        self.assertTrue(any("nothing to compare" in problem for problem in key_record.validate(bad)))
        bad = copy.deepcopy(made)
        bad["format"] = 2
        self.assertTrue(any("format 2" in problem for problem in key_record.validate(bad)))
        self.assertEqual(key_record.validate({"format": 1}), [f"no {field}" for field in
                         ("client", "row", "machine", "os", "keyboard", "recordedAt", "source", "context", "events")])

    def test_a_recording_against_a_windows_server_needs_did_on_every_event(self):
        # Its observed is compared only on that server: without `did` nothing would compare it (review 1e3d855..2b84075).
        made = copy.deepcopy(recording())
        made["context"]["server"] = "windows"
        self.assertTrue(any("Windows server" in problem for problem in key_record.validate(made)))
        for event in made["events"]:
            event["did"] = {"reserved": False, "swallow": True, "out": []}
        self.assertEqual(key_record.validate(made), [])
        del made["events"][0]["did"]
        self.assertTrue(any("Windows server" in problem for problem in key_record.validate(made)))
        made["context"]["server"] = "macOS"
        self.assertEqual(key_record.validate(made), [], "a Mac server's observed alone is compared in the unit tests")

    def test_diff_shows_another_event_and_a_time_far_off(self):
        old = recording()
        self.assertEqual(key_record.diff(old, copy.deepcopy(old)), [])
        new = copy.deepcopy(old)
        new["events"][1]["in"]["flags"] = 0x00
        new["events"][2]["t"] = 0.7
        new["events"].append({"t": 1.0, "in": {}})
        self.assertEqual(len(key_record.diff(old, new)), 3)

    def test_dump_writes_one_event_per_line_and_reads_back_the_same(self):
        made = recording()
        text = key_record.dump(made)
        self.assertEqual(json.loads(text), made)
        self.assertEqual(sum(line.startswith('  {"t"') for line in text.splitlines()), len(made["events"]))

    def test_the_command_writes_a_recording_that_check_accepts(self):
        with tempfile.TemporaryDirectory() as directory:
            log = pathlib.Path(directory) / "keys.log"
            log.write_text(LOG, encoding="utf-8")
            out = pathlib.Path(directory) / "windows" / "r.json"
            code = key_record.main(["from-keys-log", str(log), "--from-ms", "10000", "--to-ms", "11000", "--row", "kana",
                                    "--machine", "pc", "--os", "Windows 11", "--keyboard", "Comet", "--recorded-at", "2026-12-06",
                                    "--context", json.dumps(CONTEXT), "--observed", '{"by": "probe", "presses": {"104": 1}}',
                                    "--out", str(out)])
            self.assertEqual(code, 0)
            self.assertIn("keys.log 10000-11000 ms", json.loads(out.read_text(encoding="utf-8"))["source"])
            self.assertEqual(key_record.main(["check", str(out)]), 0)

    # -- a key matrix run

    MATRIX = {"groups": [{"rows": [
        {"id": "henkan", "comet": "Convert (henkan)", "probe": {"kind": "ime", "pre": "eisu"}},
        {"id": "minus", "comet": "Minus", "probe": {"kind": "chars"}},
        {"id": "arrow_right", "comet": "ArrowRight (right)", "probe": {"kind": "nav"}},
        {"id": "cmd_z", "comet": "cmd+z", "probe": {"kind": "shortcut"}},
    ]}]}

    def write_run(self, directory, *, logger_shift_ms=1000, probe_shift_ms=50_000, client_record=False, extra_context=None):
        """A run of three rows: 変換; - and shift+-; the set-up typing of the arrow row, then →. The Mac's clock starts at 0. With
        `client_record` the client's own recording replaces the key logger's: it has no ⌃Z (the window was not in front), its
        context starts with an ANSI layout that 変換 turns JIS, and `extra_context` (time, context) is put among its lines."""
        steps = [(0, ["Convert"]), (3000, ["Minus"]), (5000, ["ShiftLeft", "Minus"]), (8000, ["KeyA"]), (9200, ["ArrowRight"]),
                 (12000, ["ControlLeft", "KeyZ"])]
        hid, logged, probe = [], [], []
        vks = {"Convert": (0x1C, 0x79), "Minus": (0xBD, 0x0C), "ShiftLeft": (0xA0, 0x2A), "KeyA": (0x41, 0x1E),
               "ArrowRight": (0x27, 0x4D), "ControlLeft": (0xA2, 0x1D), "KeyZ": (0x5A, 0x2C)}
        codes = {"Convert": 0x68, "Minus": 27, "KeyA": 0, "ArrowRight": 0x7C, "KeyZ": 6}
        for start, keys in steps:
            for index, key in enumerate(keys):
                down, up = start + 10 * index, start + 130 - 10 * index
                hid += [{"t_ns": down * 1_000_000, "key": key, "state": "down"}, {"t_ns": up * 1_000_000, "key": key, "state": "up"}]
                vk, scan = vks[key]
                logged += [(down + logger_shift_ms, f"DOWN vk=0x{vk:02X} scan=0x{scan:02X}", "0x00"),
                           (up + logger_shift_ms, f"UP   vk=0x{vk:02X} scan=0x{scan:02X}", "0x80")]
            if keys[-1] in codes:
                mods = ["shift"] if "ShiftLeft" in keys else ["ctrl"] if "ControlLeft" in keys else []
                probe.append({"kind": "key", "keyCode": codes[keys[-1]], "phase": "down", "mods": mods + ["fn"] * (keys[-1] == "ArrowRight"),
                              "t_ms": start + 40 + probe_shift_ms})
                probe.append({"kind": "text", "t_ms": start + 45 + probe_shift_ms})
        hid.sort(key=lambda event: event["t_ns"])
        logged.sort()
        log = "started\n" + "".join(f"{ms:8d} LL  {text} hkl=4110411 flags={flags}\n" for ms, text, flags in logged)
        result = {"phases": ["target", "henkan: 変換", "minus: - =", "arrow_right: →", "cmd_z: ⌘Z"],
                  "checks": [{"name": "henkan: ✔？✔", "detail": "observed 'ABC -> Japanese'"}]}
        directory = pathlib.Path(directory)
        (directory / "hid-events.jsonl").write_text("".join(json.dumps(event) + "\n" for event in hid), encoding="utf-8")
        if client_record:
            context = {"server": "macOS", "mapping": "physical", "layoutIsJis": False}
            lines = [{"kind": "context", "time": logged[0][0] - 5000, "context": context}]
            for ms, text, flags in logged:
                vk, scan = (int(part.split("=0x")[1], 16) for part in text.split()[1:3])
                if vk in (0xA2, 0x5A):
                    continue
                message = "keyDown" if text.startswith("DOWN") else "keyUp"
                lines.append({"kind": "event", "time": ms, "in": {"vk": vk, "scan": scan, "flags": int(flags, 16), "message": message},
                              "did": {"reserved": False, "swallow": True, "out": []}})
                if vk == 0x1C and message == "keyDown":
                    lines.append({"kind": "context", "time": ms, "context": dict(context, layoutIsJis=True)})
            if extra_context:
                lines.append({"kind": "context", "time": extra_context[0] + logger_shift_ms, "context": extra_context[1]})
                lines.sort(key=lambda line: line["time"])
            (directory / "client-keys.jsonl").write_text("".join(json.dumps(line) + "\n" for line in lines), encoding="utf-8")
        else:
            (directory / "keys.log").write_text(log, encoding="utf-8")
        (directory / "probe-events.jsonl").write_text("".join(json.dumps(event) + "\n" for event in probe), encoding="utf-8")
        (directory / "RESULT.json").write_text(json.dumps(result), encoding="utf-8")

    def run_recordings(self, **overrides):
        with tempfile.TemporaryDirectory() as directory:
            self.write_run(directory, **overrides)
            context = None if overrides.get("client_record") else {"server": "macOS", "layoutIsJis": True}
            arguments = dict(label="run", machine="windows-pc", os_name="Windows 11", keyboard="Comet", recorded_at="2026-12-06",
                             context=context, observer="probe", source_label="test")
            return dict(key_record.matrix_run_recordings(directory, self.MATRIX, **arguments))

    def test_a_matrix_run_becomes_one_recording_per_row_without_the_set_up_typing(self):
        recordings = self.run_recordings()
        self.assertEqual(list(recordings), ["windows-pc-run-henkan.json", "windows-pc-run-minus.json", "windows-pc-run-arrow_right.json"])
        henkan = recordings["windows-pc-run-henkan.json"]
        self.assertEqual([event["in"]["vk"] for event in henkan["events"]], [0x1C, 0x1C])
        self.assertEqual(henkan["observed"]["presses"], {"104": 1})
        self.assertEqual(henkan["observed"]["serverTranslates"], {"256": 0x68, "257": 0x66, "259": 0x68, "258": 0x68})
        self.assertIn("✔？✔", henkan["note"])
        minus = recordings["windows-pc-run-minus.json"]
        self.assertEqual(len(minus["events"]), 6)
        self.assertEqual(minus["observed"]["sequence"], [{"keyCode": 27, "mods": []}, {"keyCode": 27, "mods": ["shift"]}])
        arrow = recordings["windows-pc-run-arrow_right.json"]
        self.assertEqual([event["in"]["vk"] for event in arrow["events"]], [0x27, 0x27])     # the A typed before it is left out
        self.assertEqual(arrow["observed"]["sequence"], [{"keyCode": 0x7C, "mods": []}])       # fn is not compared
        for recording in recordings.values():
            self.assertEqual(key_record.validate(recording), [])

    def test_the_clocks_are_lined_up_whatever_their_start(self):
        recordings = self.run_recordings(logger_shift_ms=123_456, probe_shift_ms=7)
        self.assertEqual(len(recordings["windows-pc-run-minus.json"]["events"]), 6)
        self.assertEqual(recordings["windows-pc-run-arrow_right.json"]["observed"]["presses"], {"124": 1})

    def test_the_clients_own_recording_gives_the_events_what_it_did_and_its_settings(self):
        recordings = self.run_recordings(client_record=True, logger_shift_ms=-40_000)
        self.assertEqual(list(recordings), ["windows-pc-run-henkan.json", "windows-pc-run-minus.json", "windows-pc-run-arrow_right.json"])
        henkan = recordings["windows-pc-run-henkan.json"]
        self.assertEqual(henkan["context"], {"server": "macOS", "mapping": "physical", "layoutIsJis": False})
        self.assertEqual(henkan["events"][0]["did"], {"reserved": False, "swallow": True, "out": []})
        self.assertIn("the client's key recorder", henkan["source"])
        # 変換 made the layout JIS: the rows after it start from that
        self.assertTrue(recordings["windows-pc-run-minus.json"]["context"]["layoutIsJis"])
        self.assertEqual([event["in"]["vk"] for event in recordings["windows-pc-run-arrow_right.json"]["events"]], [0x27, 0x27])
        for recording in recordings.values():
            self.assertEqual(key_record.validate(recording), [])
            self.assertNotIn("osKeyboardLayouts", recording["context"])

    def test_a_row_whose_window_came_to_the_front_again_or_whose_settings_changed_is_refused(self):
        again = {"server": "macOS", "mapping": "physical", "layoutIsJis": True}
        with self.assertRaisesRegex(ValueError, "came to the front again"):
            self.run_recordings(client_record=True, extra_context=(3050, again))
        with self.assertRaisesRegex(ValueError, "localInput"):
            self.run_recordings(client_record=True, extra_context=(3050, dict(again, localInput=True)))

    def test_settings_are_given_by_the_clients_recording_or_by_hand_never_both(self):
        with tempfile.TemporaryDirectory() as directory:
            self.write_run(directory, client_record=True)
            arguments = dict(label="run", machine="windows-pc", os_name="Windows 11", keyboard="Comet", recorded_at="2026-12-06",
                             observer="probe", source_label="test")
            with self.assertRaisesRegex(ValueError, "give no --context"):
                key_record.matrix_run_recordings(directory, self.MATRIX, context={"server": "macOS"}, **arguments)
        with tempfile.TemporaryDirectory() as directory:
            self.write_run(directory)
            with self.assertRaisesRegex(ValueError, "--context"):
                key_record.matrix_run_recordings(directory, self.MATRIX, context=None, **arguments)

    def test_an_android_recording_is_named_by_its_events_and_keeps_what_its_keys_showed(self):
        context = {"server": "macOS", "keyboardLayout": "automatic"}
        def event(time, action):
            return {"kind": "event", "time": time, "in": {"path": "preIme", "keyCode": 214, "scanCode": 92, "action": action,
                                                         "device": "kbd-1"}, "did": {"calls": [], "handled": True}}
        entries = [{"kind": "context", "time": 100, "context": context}, event(100, "down"),
                   {"kind": "context", "time": 230, "context": dict(context, evidence={"kbd-1": {"japaneseKeySeen": True}})},
                   event(230, "up")]
        self.assertEqual(key_record.recorder_client(entries), "android")
        recording = key_record.client_recording(entries, from_ms=0, to_ms=500, row="henkan", machine="android-tablet",
                                                os_name="Android 15", keyboard="Comet", recorded_at="2026-12-12", source="test")
        self.assertEqual(recording["client"], "android")
        self.assertEqual(recording["context"], context)                  # the replay notes the keys' evidence itself
        self.assertEqual([event["t"] for event in recording["events"]], [0, 0.13])
        self.assertEqual(key_record.validate(recording), [])
        changed = entries[:3] + [{"kind": "context", "time": 240, "context": dict(context, keyboardLayout="jis")}, event(250, "up")]
        with self.assertRaisesRegex(ValueError, "keyboardLayout"):
            key_record.client_record_row(changed, from_ms=0, to_ms=500)

    def test_an_ipad_recording_is_named_by_its_phases_and_keeps_the_type_its_keys_gave(self):
        context = {"server": "macOS", "keyboardLayout": "automatic", "evidence": {"japaneseKeySeen": False}, "keyboardType": 40}
        def event(time, phase):
            return {"kind": "event", "time": time, "in": {"phase": phase, "usage": 138, "modifierFlags": 0},
                    "did": {"handled": True, "out": []}}
        entries = [{"kind": "context", "time": 100, "context": context}, event(100, "began"),
                   {"kind": "context", "time": 230, "context": dict(context, evidence={"japaneseKeySeen": True}, keyboardType=42)},
                   event(230, "ended")]
        self.assertEqual(key_record.recorder_client(entries), "ipad")
        recording = key_record.client_recording(entries, from_ms=0, to_ms=500, row="henkan", machine="ipad",
                                                os_name="iPadOS 27", keyboard="Comet", recorded_at="2026-12-12", source="test")
        self.assertEqual(recording["client"], "ipad")
        self.assertEqual(recording["context"], context)
        self.assertEqual(key_record.validate(recording), [])

    def test_a_windows_probe_is_read_by_its_virtual_keys(self):
        keys = [{"kind": "key", "phase": "down", "vk": 0xBD, "mods": ["shift"], "repeat": False},
                {"kind": "key", "phase": "up", "vk": 0xBD, "mods": []},
                {"kind": "key", "phase": "down", "keyCode": 27, "mods": [], "repeat": True}]
        observed = key_record.observed_from_probe(keys, "probe")
        self.assertEqual(observed["presses"], {"189": 1})
        self.assertEqual(observed["repeats"], {"27": 1})
        self.assertEqual(observed["sequence"], [{"keyCode": 0xBD, "mods": ["shift"]}])

    def test_a_clients_recording_line_of_another_kind_is_refused(self):
        with self.assertRaises(ValueError):
            key_record.parse_client_record('{"kind": "release", "time": 1}\n')

    def test_a_logger_that_missed_a_key_is_refused(self):
        hid = [{"t_ns": 0, "key": "KeyA", "state": "down"}, {"t_ns": 5_000_000_000, "key": "KeyB", "state": "down"}]
        with self.assertRaises(ValueError):
            key_record.logger_offset(hid, [(100, {}, "")])

    def test_the_half_width_key_follows_the_input_source_the_row_starts_from(self):
        self.assertEqual(key_record.mac_server_translates({"probe": {"pre": "kana"}})["258"], 0x66)
        self.assertNotIn("258", key_record.mac_server_translates({"probe": {"kind": "chars"}}))

    def test_the_recordings_in_the_repository_are_fine(self):
        files = sorted(key_record.FIXTURES.glob("*/*.json"))
        self.assertTrue(files)
        for path in files:
            self.assertEqual(key_record.validate(json.loads(path.read_text(encoding="utf-8"))), [], path.name)


if __name__ == "__main__":
    unittest.main()
