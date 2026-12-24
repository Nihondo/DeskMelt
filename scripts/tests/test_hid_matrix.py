import copy
import importlib.util
import json
import pathlib
import subprocess
import sys
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
sys.path.insert(0, str(ROOT / "scripts/tests"))
sys.path.insert(0, str(ROOT / "scripts/live"))
import hid_matrix  # noqa: E402
import key_matrix  # noqa: E402
from key_matrix_fixture import fixture  # noqa: E402

GETEVENT_LIST = '''add device 1: /dev/input/event9
  name:     "Glinet Glinet Composite Device"
  events:
    KEY (0001): BTN_LEFT BTN_RIGHT
add device 2: /dev/input/event6
  name:     "Glinet Glinet Composite Device"
  events:
    KEY (0001): KEY_ESC KEY_A KEY_LEFTCTRL
add device 3: /dev/input/event1
  name:     "gpio-keys"
  events:
    KEY (0001): KEY_VOLUMEUP KEY_A
'''

US = {"Minus": ("-", "="), "Equal": ("^", "~"), "Quote": (":", "*"), "IntlRo": ("_", "_")}   # JIS engraving


class FakeEditor:
    """A document that types the way a US-layout Mac server would."""

    def __init__(self):
        self.text, self.caret, self.tis = "", 0, "ABC"

    def insert(self, ch):
        self.text = self.text[:self.caret] + ch + self.text[self.caret:]
        self.caret += len(ch)

    def key(self, name):
        shift = name.startswith("shift+")
        name = name.split("+")[-1]
        if name in US:
            self.insert(US[name][1 if shift else 0])
        elif name == "left":
            self.caret = max(0, self.caret - 1)
        elif name == "right":
            self.caret = min(len(self.text), self.caret + 1)
        elif name == "Convert":
            self.tis = "Japanese"
        elif name == "NonConvert":
            self.tis = "ABC"
        elif len(name) == 1:
            self.insert(name)


class FakeKb:
    def __init__(self, editor):
        self.editor = editor

    def tap(self, key, hold_ms=0):
        self.editor.key(key)

    def chord(self, chord, **kw):
        self.editor.key(chord)


class FakeMcp:
    def __init__(self, editor):
        self.editor = editor

    def call(self, tool, **kw):
        if tool == "key":
            self.editor.tis = "ABC" if kw["chord"] == "eisu" else "Japanese"
        return self

    def require_ok(self):
        return self


class FakeRun:
    def __init__(self):
        self.checks, self.notes = [], {}

    def phase(self, *_):
        pass

    def check(self, name, ok, detail=""):
        self.checks.append((name, ok))

    def note(self, k, v):
        self.notes[k] = v

    def log(self, *_):
        pass


def make_runner(editor):
    def set_text(wid, value):
        editor.text, editor.caret = value, len(value)
    return hid_matrix.MatrixRunner(
        t=FakeRun(), kb=FakeKb(editor), mcp=FakeMcp(editor), srv="mac-vm", wid=1, target="ipad",
        doc_text=lambda wid: editor.text, set_text=set_text,
        ssh=lambda command, stdin=None: f"id=com.apple.inputmethod.Kotoeri.RomajiTyping.Japanese" if editor.tis == "Japanese" else "id=com.apple.keylayout.ABC",
        sleep=lambda s: None)


class RecordingTests(unittest.TestCase):
    """--record (G-89): the Windows client's trigger file is put and taken away, and the recording kept in the run's folder."""

    def runner(self, directory, recorded):
        scripts = []

        def ps(script):
            scripts.append(script)
            return recorded if "Get-Content" in script else ""
        runner = hid_matrix.MatrixRunner(
            t=FakeRun(), kb=None, mcp=None, srv="mac-vm", wid=1, target="windows-pc", doc_text=None, set_text=None, ssh=None,
            sleep=lambda s: None, windows_host="pc", run_dir=directory, record=True, ps=ps)
        return runner, scripts

    def test_the_trigger_is_put_and_taken_away_and_the_recording_kept(self):
        import contextlib
        with tempfile.TemporaryDirectory() as directory:
            line = '{"kind":"event","time":5,"in":{"vk":65,"scan":30,"flags":0,"message":"keyDown"},"did":{"reserved":false,"swallow":true,"out":[]}}'
            runner, scripts = self.runner(directory, line + "\r\n")
            with contextlib.ExitStack() as stack:
                runner.start_recording(stack, [{"id": "a"}, {"id": "b"}])
                self.assertEqual(len(scripts), 1)
                self.assertIn("Remove-Item", scripts[0])            # an older recording goes first
                self.assertIn("key-record.json'", scripts[0])
                self.assertIn("ToUnixTimeSeconds() + 200", scripts[0])
                self.assertRegex(scripts[0], r'"id": "[0-9a-f]{12}"')   # another run is another trigger
            self.assertIn("Remove-Item", scripts[1])
            self.assertIn("key-record.json'", scripts[1])
            self.assertIn("Get-Content", scripts[2])
            self.assertEqual(pathlib.Path(directory, "client-keys.jsonl").read_text(encoding="utf-8"), line + "\n")
            self.assertEqual(runner.t.checks[-1][1], True)

    def test_the_trigger_is_taken_away_when_the_run_fails(self):
        import contextlib
        with tempfile.TemporaryDirectory() as directory:
            runner, scripts = self.runner(directory, "")
            with self.assertRaises(RuntimeError):
                with contextlib.ExitStack() as stack:
                    runner.start_recording(stack, [])
                    raise RuntimeError("a row failed")
            self.assertTrue(any("key-record.json'" in script and "Remove-Item" in script for script in scripts[1:]))
            self.assertEqual(runner.t.checks[-1][1], False, "an empty recording is a failed check")

    def test_the_android_client_gets_the_trigger_in_its_app_folder_by_its_own_clock(self):
        import contextlib
        with tempfile.TemporaryDirectory() as directory:
            line = '{"kind":"event","time":5,"in":{"path":"preIme","keyCode":29},"did":{"calls":[],"handled":true}}'
            commands = []

            def app_shell(command, input=None):
                commands.append((command, input))
                return {"date +%s": "1000\n", "cat files/key-record.jsonl": line + "\n"}.get(command, "")
            runner = hid_matrix.MatrixRunner(
                t=FakeRun(), kb=None, mcp=None, srv="mac-vm", wid=1, target="android-tablet", doc_text=None, set_text=None,
                ssh=None, sleep=lambda s: None, run_dir=directory, record=True, app_shell=app_shell)
            with contextlib.ExitStack() as stack:
                runner.start_recording(stack, [{"id": "a"}, {"id": "b"}])
                self.assertEqual(commands[0], ("rm -f files/key-record.jsonl", None))      # an older recording goes first
                self.assertEqual(commands[2][0], "sh -c 'cat > files/key-record.json'")
                trigger = json.loads(commands[2][1])
                self.assertEqual(trigger["until"], 1200)
                self.assertRegex(trigger["id"], r"^[0-9a-f]{12}$")      # another run is another trigger
            self.assertEqual([command for command, _ in commands[3:]],
                             ["rm -f files/key-record.json", "cat files/key-record.jsonl", "rm -f files/key-record.jsonl"])
            self.assertEqual(pathlib.Path(directory, "client-keys.jsonl").read_text(encoding="utf-8"), line + "\n")
            self.assertEqual(runner.t.checks[-1][1], True)


    def test_the_ipad_client_gets_the_trigger_in_its_container_and_the_recording_is_emptied_after(self):
        import contextlib
        with tempfile.TemporaryDirectory() as directory:
            line = '{"kind":"event","time":5,"in":{"phase":"began","usage":4},"did":{"handled":true,"out":[]}}'
            calls = []

            class Files:
                def put(self, path, text):
                    calls.append(("put", path, text))

                def get(self, path):
                    calls.append(("get", path))
                    return line + "\n"
            runner = hid_matrix.MatrixRunner(
                t=FakeRun(), kb=None, mcp=None, srv="mac-vm", wid=1, target="ipad", doc_text=None, set_text=None,
                ssh=None, sleep=lambda s: None, run_dir=directory, record=True, app_files=Files())
            with contextlib.ExitStack() as stack:
                runner.start_recording(stack, [{"id": "a"}])
                self.assertEqual(calls[0], ("put", "Library/key-record.jsonl", ""))      # an older recording goes first
                self.assertEqual(calls[1][:2], ("put", "Library/key-record.json"))
                self.assertGreater(json.loads(calls[1][2])["until"], 1_700_000_000)
                self.assertIn("id", json.loads(calls[1][2]))
            self.assertEqual(calls[2:], [("put", "Library/key-record.json", '{"until": 0}'), ("get", "Library/key-record.jsonl"),
                                         ("put", "Library/key-record.jsonl", "")])
            self.assertEqual(pathlib.Path(directory, "client-keys.jsonl").read_text(encoding="utf-8"), line + "\n")
            self.assertEqual(runner.t.checks[-1][1], True)

    def test_the_ipad_apps_files_go_through_devicectl(self):
        commands = []

        def run(command, **_):
            commands.append(command)
            if command[4] == "from":
                pathlib.Path(command[command.index("--destination") + 1]).write_text("text", encoding="utf-8")
            return subprocess.CompletedProcess(command, 0, "", "")
        files = hid_matrix.IOSAppFiles("DEVICE", run=run)
        files.put("Library/key-record.json", "{}")
        self.assertEqual(files.get("Library/key-record.jsonl"), "text")
        self.assertEqual(commands[0][:5], ["xcrun", "devicectl", "device", "copy", "to"])
        failing = hid_matrix.IOSAppFiles("DEVICE", run=lambda command, **_: subprocess.CompletedProcess(command, 1, "", "no such app"))
        with self.assertRaisesRegex(RuntimeError, "no such app"):
            failing.put("Library/key-record.json", "{}")
        self.assertEqual(failing.get("Library/key-record.jsonl"), "")
        for command in commands:
            self.assertEqual(command[command.index("--domain-identifier") + 1], "com.dmng.deskmelt.DeskMeltiOS")
            self.assertEqual(command[command.index("--device") + 1], "DEVICE")


class PureHelperTests(unittest.TestCase):
    def test_comet_node_is_the_glinet_keyboard_with_key_a(self):
        self.assertEqual(hid_matrix.comet_keyboard_node(GETEVENT_LIST), "/dev/input/event6")
        self.assertIsNone(hid_matrix.comet_keyboard_node(GETEVENT_LIST, "Nothing"))

    def test_getevent_downs_only(self):
        raw = "[1.0] EV_KEY       KEY_GRAVE            DOWN\n[1.1] EV_KEY       KEY_GRAVE            UP\n[2.0] EV_KEY       KEY_RIGHT            DOWN\n"
        self.assertEqual(hid_matrix.parse_getevent_downs(raw), ["KEY_GRAVE", "KEY_RIGHT"])

    def test_ll_downs_with_extended_keys(self):
        log = ("   2057 LL  UP   vk=0xF4 scan=0x29 hkl=4110411 flags=0x80\n"
               "   2058 LL  DOWN vk=0xF3 scan=0x29 hkl=4110411 flags=0x00\n"
               "   3000 LL  DOWN vk=0x25 scan=0x4B hkl=4110411 flags=0x01\n"
               "     55 LL  DOWN vk=0x7C scan=0x64 hkl=4110411 flags=0x10\n"
               "   3100 RAW MAKE  make=0x4B vk=0x25 msg=0x100 e0=1 e1=0 dev=1\n")
        self.assertEqual(hid_matrix.parse_ll_downs(log), ["0x29", "E0:0x4B"])

    def test_find_in_order_does_not_reuse_a_match(self):
        seen = ["KEY_A", "KEY_B", "KEY_A"]
        self.assertEqual(hid_matrix.find_in_order(seen, ["KEY_A"], 0), (True, 1))
        self.assertEqual(hid_matrix.find_in_order(seen, ["KEY_A"], 1), (True, 3))
        self.assertEqual(hid_matrix.find_in_order(seen, ["KEY_A"], 3), (False, 3))
        self.assertEqual(hid_matrix.find_in_order(seen, ["KEY_B", "KEY_A"], 0), (True, 3))
        self.assertEqual(hid_matrix.find_in_order(seen, ["KEY_A", "KEY_Z"], 0), (False, 0))

    def test_row_key_takes_the_leading_key_name(self):
        self.assertEqual(hid_matrix.row_key({"comet": "Backquote (hankaku)"}), "Backquote")
        self.assertEqual(hid_matrix.row_key({"comet": "Lang1（要 patch-lang-keys.sh）"}), "Lang1")
        self.assertEqual(hid_matrix.row_key({"comet": "Lang1 (patch-lang-keys.sh)"}), "Lang1")

    def test_tis_name(self):
        self.assertEqual(hid_matrix.tis_name("id=com.apple.inputmethod.Kotoeri.RomajiTyping.Japanese mode=x"), "Japanese")
        self.assertEqual(hid_matrix.tis_name("id=com.apple.keylayout.ABC mode=-"), "ABC")

    def test_select_rows_by_group_and_id(self):
        data = fixture()
        all_rows = hid_matrix.select_rows(data)
        self.assertTrue(all(r["probe"] for r in all_rows))
        self.assertEqual([r["id"] for r in hid_matrix.select_rows(data, {"henkan"})], ["henkan"])
        self.assertTrue(all(any(r in g["rows"] for g in data["groups"] if g["id"] == "C") for r in hid_matrix.select_rows(data, {"C"})))


class ServerPlatformTests(unittest.TestCase):
    """What a row expects can differ by the server's platform (docs/ref/keyprobe.md): `…_win` keys of a row's probe override the base
    ones for a Windows server (⌘ is Ctrl, the symbols follow the PC's layout, 変換 / 無変換 are keys of their own)."""
    ROW = {"id": "x", "pc": "x", "mac": "x", "comet": "Minus", "probe": {
        "kind": "chars", "cases": [["Minus", "-"]], "cases_win": [["Minus", "="]],
        "expect": "Japanese", "expect_win": "ABC"}}

    def test_a_windows_server_takes_the_overrides_and_a_mac_server_ignores_them(self):
        win = hid_matrix.effective_probe(self.ROW, "win")
        self.assertEqual(win["cases"], [["Minus", "="]])
        self.assertEqual(win["expect"], "ABC")
        self.assertNotIn("cases_win", win)
        mac = hid_matrix.effective_probe(self.ROW, "mac")
        self.assertEqual(mac["cases"], [["Minus", "-"]])
        self.assertEqual(mac["expect"], "Japanese")
        self.assertNotIn("expect_win", mac)
        self.assertIn("cases_win", self.ROW["probe"])      # the row itself is not changed

    def test_the_runner_judges_a_row_by_the_servers_expectation(self):
        # The fake server types "-" for Minus: that is what a Mac server's row expects, and not what the Windows override expects.
        runner = make_runner(FakeEditor())
        runner.server_platform = "mac"
        effect, observed = runner.probe_chars(self.ROW)
        self.assertEqual(effect, hid_matrix.mark(True), observed)
        runner.server_platform = "win"
        effect, observed = runner.probe_chars(self.ROW)
        self.assertEqual(effect, hid_matrix.mark(False), observed)

    def test_the_result_of_another_server_goes_to_its_own_column(self):
        self.assertEqual(hid_matrix.machine_column("android-tablet", "mac-vm"), "android-tablet")
        self.assertEqual(hid_matrix.machine_column("android-tablet", "windows-pc"), "android-tablet@windows-pc")


class MergeTests(unittest.TestCase):
    def test_merge_marks_keeps_unmeasured_layers(self):
        self.assertEqual(hid_matrix.merge_cell("✔？？", "？✔✗"), "✔✔✗")
        self.assertEqual(key_matrix.merge_marks("？？？", "✔？✔"), "✔？✔")
        self.assertEqual(key_matrix.merge_marks("不", "✔✔✔"), "✔✔✔")   # a different length is replaced

    def test_merge_into_matrix(self):
        data = fixture()
        result = {"machine": "android-tablet", "date": "20261124", "rows": {"minus": {"cell": "✔✔✔", "observed": ["-", "_"]}, "nope": {"cell": "✔✔✔"}}}
        changed = key_matrix.merge(copy.deepcopy(data), "android-tablet", result)
        self.assertEqual(changed, ["minus"])
        merged = copy.deepcopy(data)
        key_matrix.merge(merged, "android-tablet", result)
        cell = next(r for g in merged["groups"] for r in g["rows"] if r["id"] == "minus")["cells"]["android-tablet"]
        self.assertEqual(cell[0], "✔✔✔")
        self.assertIn("観測", cell[1])
        self.assertEqual(key_matrix.validate(merged), [])
        # a second merge replaces the observation and keeps the rest of the note
        row = next(r for g in merged["groups"] for r in g["rows"] if r["id"] == "minus")
        row["cells"]["android-tablet"] = ["✔✔✔", "元の脚注 [20261101 観測: old]"]
        key_matrix.merge(merged, "android-tablet", result)
        cell = row["cells"]["android-tablet"]
        self.assertTrue(cell[1].startswith("元の脚注 [20261124 観測:"), cell[1])
        self.assertNotIn("old", cell[1])


class ExpectLayoutTests(unittest.TestCase):
    def test_ansi_cases_are_the_us_characters_at_the_same_positions(self):
        cases = [["Minus", "-"], ["shift+Minus", "="], ["Equal", "^"], ["shift+Equal", "~"], ["Quote", ":"], ["shift+Quote", "*"]]
        self.assertEqual(hid_matrix.ansi_cases(cases),
                         [["Minus", "-"], ["shift+Minus", "_"], ["Equal", "="], ["shift+Equal", "+"], ["Quote", "'"], ["shift+Quote", '"']])

    def test_a_key_with_no_us_character_has_no_expectation(self):
        self.assertEqual(hid_matrix.ansi_cases([["IntlRo", None], ["shift+IntlYen", "|"]]), [["IntlRo", None], ["shift+IntlYen", None]])

    def test_every_symbol_row_of_the_table_has_an_ansi_expectation_or_none(self):
        for group in fixture()["groups"]:
            for row in group["rows"]:
                if row.get("probe", {}).get("kind") == "chars":
                    for chord, expect in hid_matrix.ansi_cases(row["probe"]["cases"]):
                        self.assertTrue(expect is None or len(expect) == 1, (row["id"], chord, expect))

    def test_an_ansi_result_is_written_apart_and_refused_by_the_merge(self):
        import json, tempfile, pathlib
        base = tempfile.mkdtemp()
        path = hid_matrix.write_result("android-tablet", {"minus": {"cell": "✔✔✔", "observed": ["-", "_"]}}, base=base, today="20261124",
                                       context={"expectLayout": "ansi"}, suffix="-ansi")
        self.assertEqual(pathlib.Path(path).name, "android-tablet-ansi-20261124.json")
        out = tempfile.mkdtemp()
        source = pathlib.Path(out, "matrix.json")
        source.write_text(json.dumps(fixture()), encoding="utf-8")
        self.assertEqual(key_matrix.main(["merge", str(path), "--source", str(source)]), 1)
        self.assertEqual(json.loads(source.read_text(encoding="utf-8")), fixture())     # untouched
        # a run for JIS (no expectLayout, or "jis") is merged as before
        jis = hid_matrix.write_result("android-tablet", {"minus": {"cell": "✔✔✔", "observed": ["-", "="]}}, base=base, today="20261124")
        self.assertEqual(key_matrix.main(["merge", str(jis), "--source", str(source)]), 0)


class RunnerTests(unittest.TestCase):
    def rows(self, *ids):
        data = fixture()
        return hid_matrix.select_rows(data, set(ids))

    def test_chars_probe_passes_and_fails(self):
        editor = FakeEditor()
        runner = make_runner(editor)
        minus = self.rows("minus")[0]
        self.assertEqual(runner.probe_chars(minus)[0], hid_matrix.OK)
        bad = copy.deepcopy(minus)
        bad["probe"]["cases"][0][1] = "_"
        self.assertEqual(runner.probe_chars(bad)[0], hid_matrix.BAD)

    def test_observe_only_chars_are_not_judged(self):
        effect, observed = make_runner(FakeEditor()).probe_chars(self.rows("intlro")[0])
        self.assertEqual(effect, hid_matrix.UNK)
        self.assertEqual(len(observed), 2)

    def test_smart_quotes_are_normalised(self):
        editor = FakeEditor()
        editor.text = "’"
        self.assertEqual(make_runner(editor).text(), "'")

    def test_nav_probe(self):
        runner = make_runner(FakeEditor())
        self.assertEqual(runner.probe_nav(self.rows("arrow_left")[0]), (hid_matrix.OK, "axb"))
        self.assertEqual(runner.probe_nav(self.rows("arrow_right")[0]), (hid_matrix.OK, "axb"))

    def test_ime_probe_sets_the_pre_state_and_judges_the_change(self):
        editor = FakeEditor()
        runner = make_runner(editor)
        self.assertEqual(runner.probe_ime(self.rows("henkan")[0]), (hid_matrix.OK, "ABC -> Japanese"))
        self.assertEqual(runner.probe_ime(self.rows("muhenkan")[0]), (hid_matrix.OK, "Japanese -> ABC"))
        runner.probe_ime(self.rows("henkan")[0])
        self.assertEqual(editor.tis, "ABC")      # left on ABC after a row that switched to Japanese

    def test_full_run_builds_cells_and_checks(self):
        editor = FakeEditor()
        runner = make_runner(editor)
        results = runner.run(self.rows("minus", "henkan"))
        self.assertEqual(results["minus"]["cell"], "？？✔")       # no OS / client collector for an iPad
        self.assertEqual(results["henkan"]["cell"], "？？✔")
        self.assertTrue(all(ok for _, ok in runner.t.checks))
        path = hid_matrix.write_result("ipad", results, base=tempfile.mkdtemp(), today="20261124")
        self.assertEqual(json.loads(path.read_text())["rows"]["minus"]["cell"], "？？✔")
        # a second, partial run of the same day keeps the other rows
        again = hid_matrix.write_result("ipad", {"henkan": {"cell": "✔✔✔", "observed": "x"}}, base=path.parent, today="20261124")
        rows = json.loads(again.read_text())["rows"]
        self.assertEqual((rows["minus"]["cell"], rows["henkan"]["cell"]), ("？？✔", "✔✔✔"))

    def test_a_target_mismatch_stops_the_run(self):
        """The safety guard (`guard_front_app`) raises `TargetMismatch`, a `CometError`: it must end the run, not count as one
        key the Comet could not send."""
        editor = FakeEditor()
        runner = make_runner(editor)
        probed = []

        def mismatch(row):
            probed.append(row["id"])
            raise hid_matrix.TargetMismatch("another app is in front")
        runner.probe_chars = mismatch
        with self.assertRaises(hid_matrix.TargetMismatch):
            runner.run(self.rows("minus", "intlro"))
        self.assertEqual(len(probed), 1)


class FakeProbe:
    """The key probe of a server, fed by `ProbeKb`: it keeps the events it would have written and the state of its window."""
    MAC_F = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111]

    def __init__(self, platform="mac"):
        self.platform, self.events_log, self.held, self.focused, self.mode = platform, [], [], True, "abc"
        self.steals_focus_on = set()          # F keys that take the focus away (Mission Control, Show Desktop)
        self.drops = set()                    # keys that never arrive
        self.cleared = 0

    # what the runner calls
    def last_seq(self):
        return len(self.events_log)

    def events(self, since=0):
        return [e for e in self.events_log if e["seq"] > since]

    def settle(self, quiet=0.3, timeout=5.0):
        return self.last_seq()

    def mods_held(self):
        return list(self.held)

    def status(self, timeout=5.0):
        return {"focused": self.focused, "mods": list(self.held)}

    def clear(self):
        self.cleared += 1

    def text(self):
        return ""

    def set_source(self, mode, timeout=10.0):
        self.mode = mode

    def source_mode(self):
        return self.mode

    # what the keyboard does
    def key_down(self, name, mods):
        if name in self.drops:
            return
        if name.startswith("F") and name[1:].isdigit():
            n = int(name[1:])
            fields = {"keyCode": self.MAC_F[n - 1]} if self.platform == "mac" else {"vk": 0x70 + n - 1}
        else:
            fields = {"keyCode": 0} if self.platform == "mac" else {"vk": 0x41}
        self.events_log.append({"seq": len(self.events_log) + 1, "kind": "key", "phase": "down", "mods": mods, "escape": name == "Escape", **fields})
        if name in self.steals_focus_on:
            self.focused = False
        if name == "Escape":
            self.focused = True


class ProbeKb:
    """A Comet whose keys reach a FakeProbe. `swap`: a Windows client (its Ctrl is ⌘ and its Win key ⌃ for a Mac server)."""
    NAMES = {"ctrl": "ctrl", "cmd": "meta", "shift": "shift", "alt": "alt"}

    def __init__(self, probe, swap=False):
        self.probe, self.swap = probe, swap

    def _mods(self, names):
        mods = [self.NAMES[n] for n in names]
        if self.swap:
            mods = [{"ctrl": "meta", "meta": "ctrl"}.get(m, m) for m in mods]
        return mods

    def tap(self, key, hold_ms=0):
        self.probe.key_down(key, [])

    def chord(self, chord, **kw):
        *names, key = chord.split("+")
        mods = self._mods(names)
        if key == "Space" and mods == ["ctrl"] and not self.probe.drops:
            self.probe.mode = "japanese" if self.probe.mode == "abc" else "abc"
        self.probe.key_down(key, mods)


def make_probe_runner(target="android-tablet", platform="mac", swap=False, probe=None):
    probe = probe or FakeProbe(platform)
    runner = hid_matrix.MatrixRunner(
        t=FakeRun(), kb=ProbeKb(probe, swap=swap), mcp=None, srv="mac-vm", wid=1, target=target,
        doc_text=lambda wid: "", set_text=lambda wid, value: None, ssh=lambda command, stdin=None: "",
        sleep=lambda s: None, probe=probe, server_platform=platform)
    return runner, probe


class ProbeRowTests(unittest.TestCase):
    """The K0 rows: modifier keys, F keys and the input source shortcut, judged from the key probe's record of what arrived."""

    def row(self, row_id):
        return hid_matrix.select_rows(fixture(), {row_id})[0]

    def test_key_downs_leave_out_modifier_keys_of_a_windows_probe(self):
        events = [{"kind": "key", "phase": "down", "vk": 0x11, "mods": ["ctrl"]}, {"kind": "key", "phase": "down", "vk": 0x41, "mods": ["ctrl"]},
                  {"kind": "key", "phase": "up", "vk": 0x41, "mods": ["ctrl"]}, {"kind": "text", "text": "a"}]
        self.assertEqual([e["vk"] for e in hid_matrix.key_downs(events)], [0x41])
        self.assertEqual(hid_matrix.chord_mods({"mods": ["ctrl", "caps", "fn"]}), {"ctrl"})

    def test_modifier_row_passes_when_the_server_saw_that_modifier(self):
        runner, _ = make_probe_runner("android-tablet")
        self.assertEqual(runner.probe_modifier(self.row("ctrl")), (hid_matrix.OK, "mods ['ctrl']"))
        self.assertEqual(runner.probe_modifier(self.row("shift"))[0], hid_matrix.OK)

    def test_a_windows_client_swaps_ctrl_and_win_for_a_mac_server(self):
        runner, _ = make_probe_runner("windows-pc", swap=True)
        self.assertEqual(runner.probe_modifier(self.row("ctrl")), (hid_matrix.OK, "mods ['meta']"))
        self.assertEqual(runner.probe_modifier(self.row("meta")), (hid_matrix.OK, "mods ['ctrl']"))
        runner, _ = make_probe_runner("android-tablet", swap=True)      # the same swap on a client that must not have it is a failure
        self.assertEqual(runner.probe_modifier(self.row("ctrl"))[0], hid_matrix.BAD)

    def test_a_modifier_that_is_still_held_or_does_not_arrive_fails(self):
        runner, probe = make_probe_runner("android-tablet")
        probe.held = ["ctrl"]
        self.assertEqual(runner.probe_modifier(self.row("ctrl"))[0], hid_matrix.BAD)
        runner, probe = make_probe_runner("android-tablet")
        probe.drops = {"a"}
        self.assertEqual(runner.probe_modifier(self.row("ctrl")), (hid_matrix.BAD, "no key reached the server's window"))

    def test_a_windows_server_mapping_is_observed_not_judged(self):
        runner, _ = make_probe_runner("android-tablet", platform="win")
        effect, observed = runner.probe_modifier(self.row("ctrl"))
        self.assertEqual((effect, observed), (hid_matrix.UNK, "mods ['ctrl']"))
        self.assertEqual(runner.probe_modifier(self.row("shift"))[0], hid_matrix.OK)      # shift is the same on both

    def test_a_windows_client_does_not_swap_towards_a_windows_server(self):
        runner, _ = make_probe_runner("windows-pc", platform="win", swap=False)
        for row_id in ("ctrl", "meta"):
            self.assertEqual(runner.probe_modifier(self.row(row_id))[0], hid_matrix.UNK)      # observed, not judged
        self.assertEqual(runner.probe_modifier(self.row("ctrl"))[1], "mods ['ctrl']")
        runner, _ = make_probe_runner("windows-pc", platform="win")
        self.assertEqual(runner.chord_for({"chord": "ctrl+Space", "chord_winclient": "cmd+Space"}), "ctrl+Space")
        runner, _ = make_probe_runner("windows-pc", platform="mac")
        self.assertEqual(runner.chord_for({"chord": "ctrl+Space", "chord_winclient": "cmd+Space"}), "cmd+Space")

    def test_modifier_and_fkeys_need_the_key_probe(self):
        runner, _ = make_probe_runner("android-tablet")
        runner.probe = None
        self.assertEqual(runner.probe_modifier(self.row("ctrl"))[0], hid_matrix.UNK)
        self.assertEqual(runner.probe_fkeys(self.row("fkeys"))[0], hid_matrix.UNK)

    def test_all_twelve_f_keys_arrive_on_a_mac_and_a_windows_server(self):
        for platform in ("mac", "win"):
            runner, _ = make_probe_runner("android-tablet", platform=platform)
            self.assertEqual(runner.probe_fkeys(self.row("fkeys")), (hid_matrix.OK, "all arrived"), platform)

    def test_f10_is_followed_by_a_second_f10_on_a_windows_server_only(self):
        # Escape ended the menu mode too, but on Android it also leaves the stage (android-tablet Pad 2, 2026-11-27): a second F10 does not.
        for platform in ("win", "mac"):
            runner, probe = make_probe_runner("android-tablet", platform=platform)
            runner.probe_fkeys(self.row("fkeys"))
            f10 = [e for e in probe.events_log if e.get("keyCode" if platform == "mac" else "vk") == (109 if platform == "mac" else 0x79)]
            self.assertEqual(len(f10), 1 + (1 if platform == "win" else 0), platform)

    def test_a_missing_f_key_is_named(self):
        runner, probe = make_probe_runner("android-tablet")
        probe.drops = {"F5", "F9"}
        self.assertEqual(runner.probe_fkeys(self.row("fkeys")), (hid_matrix.BAD, "missing F5, F9"))

    def test_an_f_key_that_takes_the_focus_is_followed_by_escape(self):
        runner, probe = make_probe_runner("android-tablet")
        probe.steals_focus_on = {"F3"}
        effect, observed = runner.probe_fkeys(self.row("fkeys"))
        self.assertEqual(effect, hid_matrix.OK)
        self.assertIn("F3: focus lost, Escape gave it back", observed)
        self.assertTrue(probe.focused)

    def test_ctrl_space_changes_the_input_source_and_leaves_it_on_abc(self):
        runner, probe = make_probe_runner("android-tablet")
        self.assertEqual(runner.probe_input_source(self.row("ctrl_space")), (hid_matrix.OK, "ABC -> Japanese"))
        self.assertEqual(probe.mode, "abc")

    def test_a_windows_client_sends_win_space_for_it(self):
        runner, probe = make_probe_runner("windows-pc", swap=True)
        self.assertEqual(runner.chord_for(self.row("ctrl_space")["probe"]), "cmd+Space")
        runner.kb.chord = lambda chord, **kw: setattr(probe, "mode", "japanese") if chord == "cmd+Space" else None
        self.assertEqual(runner.probe_input_source(self.row("ctrl_space"))[0], hid_matrix.OK)
        self.assertEqual(make_probe_runner("android-tablet")[0].chord_for(self.row("ctrl_space")["probe"]), "ctrl+Space")

    def test_an_input_source_that_does_not_change_fails_and_a_windows_server_is_observed(self):
        runner, probe = make_probe_runner("android-tablet")
        probe.drops = {"Space"}
        self.assertEqual(runner.probe_input_source(self.row("ctrl_space")), (hid_matrix.BAD, "ABC -> ABC"))
        runner, _ = make_probe_runner("android-tablet", platform="win")
        effect, observed = runner.probe_input_source(self.row("ctrl_space"))
        self.assertEqual(effect, hid_matrix.UNK)
        self.assertIn("(observed)", observed)

    def test_the_new_rows_have_the_os_keys_they_expect(self):
        for row_id in ("shift", "ctrl", "meta", "fkeys", "ctrl_space"):
            self.assertEqual(set(self.row(row_id)["os_expect"]), {"android", "windows"}, row_id)
        self.assertEqual(len(self.row("fkeys")["os_expect"]["android"]), 12)


if __name__ == "__main__":
    unittest.main()
