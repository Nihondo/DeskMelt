"""Matrix mode of hid_keys_check.py (G-67): send every row of docs/ref/key-matrix.json that has a probe through the Comet and
record the three layers per row: [OS delivered][client sent][server effect].

  python3 -I scripts/live/hid_keys_check.py --target android-tablet --window-id ID --matrix [--rows A,C,henkan] --close
  python3 -I scripts/key_matrix.py merge docs/tests/key-matrix/android-tablet-<date>.json   # puts the result into the matrix

Layers (a mark each: ✔ as expected, ✗ not, ？ not measured):
  1. OS: Android `getevent -lt` on the Comet's keyboard node (Linux KEY_* in order); Windows low-level hook lines (scan codes + extended flag, a logger
     running in the signed-in desktop; Raw Input is silent for keys the client forwards). iPad: not measurable from here (？).
  2. client: Android debug build's `hardware key down -> … sent=true` log lines, per row. Others: ？.
  3. server: mac-vm's document text (characters, arrows, ⌘ shortcuts) or mac-vm's input source (TIS, read once through ssh).
The OS layer is matched in order (each row's expected keys must appear after the previous row's match), so a key seen twice
cannot satisfy two rows. Rows with `probe.kind` ime / chars / tap_twice / nav / shortcut / modifier / fkeys / input_source are run,
others are skipped. `modifier` and `fkeys` read the key events of the key probe (the modifiers held and the key codes that arrived), so
with TextEdit as the typing target they are not judged (？). Rows without a probe stay by hand (the ⌃⌥⌘←/→ stage switch needs two open
windows; ⌘Tab moves the focus of the client away from the test window).
"""
import contextlib
import datetime
import json
import pathlib
import re
import subprocess
import tempfile
import time
import uuid

from testlib.hidkbd import ANDROID_TARGETS, WINDOWS_TARGETS, CometError, TargetMismatch
from testlib.lab import device_role

# The Windows client's local folder and its recorder's files (dm_client_core::key_recording TRIGGER_FILE, RECORD_FILE); the Android
# client has the same two in its app folder (`files/`, reached with `run-as`, which only a debuggable build allows).
RECORD_FOLDER = "$d = Join-Path $env:LOCALAPPDATA 'DeskMelt\\Client'"
TRIGGER_FILE = "key-record.json"
RECORD_FILE = "key-record.jsonl"
# The iPad client (a Debug build) has them in its container's Library folder, reached with `devicectl device copy`, which cannot
# remove a file: the trigger is stopped by one whose end has passed and the recording is emptied (HardwareKeyRecorder.swift).
IOS_APP = "com.dmng.deskmelt.DeskMeltiOS"
IOS_FOLDER = "Library"

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
OK, BAD, UNK = "✔", "✗", "？"
SHORT = {"hold_ms": 60, "gap_ms": 30}
QUOTES = str.maketrans({"‘": "'", "’": "'", "“": '"', "”": '"'})   # TextEdit's smart quotes
TIS_STATE = {"eisu": "ABC", "kana": "Japanese"}
NEEDS_PROBE = "needs the key probe (--editor keyprobe): it reads the key events the server received"
# Windows virtual keys of the modifiers: the probe records their key-downs too (a Mac probe reports modifiers as `mods` events).
MODIFIER_VKS = {0x10, 0x11, 0x12, 0x5B, 0x5C, 0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5}
IGNORED_MODS = {"caps", "fn"}                    # the lock state and the fn flag of arrow / F keys say nothing about the chord


# -- pure helpers ----------------------------------------------------------------------------
def parse_getevent_devices(text):
    """`getevent -il` -> [{"path", "name", "keys": set of KEY_* it can send}]."""
    devices, current = [], None
    for line in text.splitlines():
        m = re.match(r"add device \d+: (\S+)", line)
        if m:
            current = {"path": m.group(1), "name": "", "keys": set()}
            devices.append(current)
        elif current is not None:
            n = re.search(r'name:\s+"(.*)"', line)
            if n:
                current["name"] = n.group(1)
            current["keys"].update(re.findall(r"\b(KEY_[A-Z0-9_]+)\b", line))
    return devices


def comet_keyboard_node(text, name_part="Glinet"):
    for d in parse_getevent_devices(text):
        if name_part.lower() in d["name"].lower() and "KEY_A" in d["keys"]:
            return d["path"]
    return None


def parse_getevent_downs(raw):
    """`getevent -lt` output -> the KEY_* names that went down, in order."""
    return [m.group(1) for m in re.finditer(r"EV_KEY\s+(KEY_[A-Z0-9_]+)\s+DOWN", raw)]


def parse_ll_downs(log):
    """The Windows logger's low-level hook lines `LL  DOWN vk=0x25 scan=0x4B hkl=… flags=0x01` -> ["0x29", "E0:0x4B", …].
    The hook sits at the front of the chain, so it sees every key even when the DeskMelt client's own hook swallows it to
    forward it (Raw Input, which the same logger also records, then stays silent for those keys)."""
    tokens = []
    for line in log.splitlines():
        m = re.search(r"LL\s+(?:DOWN|SDWN)\s+vk=0x[0-9A-Fa-f]+\s+scan=0x([0-9A-Fa-f]+)\s+hkl=\S+\s+flags=0x([0-9A-Fa-f]+)", line)
        if m and int(m.group(1), 16) != 0x64:      # 0x64 = the logger's own F13 self test
            tokens.append(("E0:" if int(m.group(2), 16) & 1 else "") + f"0x{int(m.group(1), 16):02X}")
    return tokens


def find_in_order(seen, expected, start=0):
    """Every token of `expected` found in `seen` in order from `start`: (True, index after the last) or (False, start)."""
    pos = start
    for token in expected:
        while pos < len(seen) and seen[pos] != token:
            pos += 1
        if pos >= len(seen):
            return False, start
        pos += 1
    return True, pos


def key_downs(events):
    """The key-down events of a key probe's event list that are not modifier keys themselves (each carries the modifiers held:
    `mods`; a Mac `keyCode`, a Windows `vk`)."""
    return [e for e in events if e.get("kind") == "key" and e.get("phase") == "down" and e.get("vk") not in MODIFIER_VKS]


def chord_mods(event):
    """The modifiers of a key event as a set, without the lock state and fn."""
    return set(event.get("mods") or []) - IGNORED_MODS


def mark(ok):
    return OK if ok else BAD


def effective_probe(row, platform):
    """The row's probe spec for a server of this platform ("mac" or "win"): a key `<name>_win` overrides `<name>` for a Windows server
    (⌘ is Ctrl there, the symbols follow the PC's layout, 変換 / 無変換 reach it as keys of their own) and is ignored for a Mac."""
    probe = {}
    for key, value in row["probe"].items():
        if not key.endswith("_win"):
            probe[key] = value
    if platform == "win":
        for key, value in row["probe"].items():
            if key.endswith("_win"):
                probe[key[:-4]] = value
    return probe


def machine_column(target, server):
    """The column of the table a run belongs to: the client, and for a server other than mac-vm `client@server` (what the same client
    does to another kind of server is another column)."""
    return target if device_role(server) == "mac-vm" else f"{target}@{server}"


def row_key(row):
    """The Comet key name of a row ("Backquote (hankaku)" -> "Backquote", "Lang1（要 …）" -> "Lang1")."""
    return re.match(r"[A-Za-z0-9]+", row["comet"]).group(0)


# What a US (ANSI) keyboard types at the positions of the symbol rows, unshifted and shifted: the expectation of `--expect-layout ansi`,
# for a client whose OS (and so whose keys) take the Comet for an ANSI keyboard.
US_CHARS = {
    "Minus": ("-", "_"), "Equal": ("=", "+"), "BracketLeft": ("[", "{"), "BracketRight": ("]", "}"), "Backslash": ("\\", "|"),
    "Semicolon": (";", ":"), "Quote": ("'", '"'), "Backquote": ("`", "~"), "Comma": (",", "<"), "Period": (".", ">"), "Slash": ("/", "?"),
}


def ansi_cases(cases):
    """The `chars` cases of a row for an ANSI keyboard: the US characters at the same positions. A chord with no US character
    (ろ, ¥) has no expectation (None: observed, not judged)."""
    result = []
    for chord, _jis in cases:
        shift, _, key = chord.rpartition("+")
        pair = US_CHARS.get(key)
        result.append([chord, pair[1 if shift == "shift" else 0] if pair else None])
    return result


def select_rows(data, wanted=None):
    """The rows with a probe, in file order; `wanted` = group ids ("A") and/or row ids."""
    rows = []
    for group in data["groups"]:
        for row in group["rows"]:
            if "probe" not in row:
                continue
            if wanted and group["id"] not in wanted and row["id"] not in wanted:
                continue
            rows.append(row)
    return rows


def tis_name(output):
    if "Japanese" in output or "Kotoeri" in output:
        return "Japanese"
    if "ABC" in output:
        return "ABC"
    return output.strip()[:40] or "?"


def merge_cell(existing, result):
    """Layer by layer: a measured mark (✔ ✗) replaces the old one, ？ keeps it. `existing` / `result` are marks strings."""
    old = existing if existing and len(existing) == len(result) else "？" * len(result)
    return "".join(new if new != UNK else prev for prev, new in zip(old, result))


class IOSAppFiles:
    """Files of the iPad app's container (`xcrun devicectl device copy to / from`, the domain appDataContainer)."""

    def __init__(self, device, app=IOS_APP, run=subprocess.run):
        self.device, self.app, self.run = device, app, run

    def _copy(self, direction, source, destination):
        result = self.run(["xcrun", "devicectl", "device", "copy", direction, "--device", self.device, "--domain-type", "appDataContainer",
                           "--domain-identifier", self.app, "--source", source, "--destination", destination, "--quiet"],
                          capture_output=True, text=True, timeout=60)
        return result

    def put(self, path, text):
        with tempfile.TemporaryDirectory() as folder:
            local = pathlib.Path(folder) / pathlib.PurePosixPath(path).name
            local.write_text(text, encoding="utf-8")
            result = self._copy("to", str(local), path)
            if result.returncode != 0:
                raise RuntimeError(f"devicectl could not put {path} into {self.app}: {(result.stderr or '').strip()[:300]}")

    def get(self, path):
        with tempfile.TemporaryDirectory() as folder:
            local = pathlib.Path(folder) / pathlib.PurePosixPath(path).name
            if self._copy("from", path, str(local)).returncode != 0 or not local.exists():
                return ""
            return local.read_text(encoding="utf-8")


# -- the run ---------------------------------------------------------------------------------
class MatrixRunner:
    """Everything that touches a device is passed in, so that a test can drive it with fakes."""

    def __init__(self, *, t, kb, mcp, srv, wid, target, doc_text, set_text, ssh, sleep=time.sleep,
                 adb=None, serial=None, windows_host=None, run_dir=None, expect_layout="jis", probe=None, server_platform="mac",
                 record=False, ps=None, app_shell=None, app_files=None):
        # `probe`: a testlib.keyprobe.KeyProbe, the typing target of the key probe (G-70). Without it the target is TextEdit, read and
        # set through `doc_text` / `set_text`, and the input source is read with the TIS tool over ssh.
        self.probe = probe
        self.server_platform = server_platform      # "mac" or "win": which expectation of a row applies (`effective_probe`)
        self.expect_layout = expect_layout     # "jis": the characters printed on a JIS keyboard; "ansi": the US characters
        self.t, self.kb, self.mcp, self.srv, self.wid, self.target = t, kb, mcp, srv, wid, target
        self.doc_text, self.set_text, self.ssh, self.sleep = doc_text, set_text, ssh, sleep
        self.adb, self.serial, self.windows_host = adb, serial, windows_host
        self.cmd = "ctrl" if target in WINDOWS_TARGETS else "cmd"
        self.run_dir = pathlib.Path(run_dir) if run_dir else pathlib.Path(tempfile.mkdtemp())
        self.meta_resets = 0
        # `record`: the client records its own key events for the replay tests (G-89) while the rows run; `ps` runs a PowerShell
        # script on a Windows client (testlib.ps with its host), `app_shell(command, input=None)` a command in an Android client's
        # app folder (`adb shell run-as <app> <command>`) and gives its output, `app_files` the iPad app's files (IOSAppFiles).
        self.record, self.ps, self.app_shell, self.app_files = record, ps, app_shell, app_files

    # -- input helpers
    def press(self, chord):
        if "+" in chord:
            self.kb.chord(chord, **SHORT)
        else:
            self.kb.tap(chord, hold_ms=60)
        self.sleep(0.5)
        if self.probe is not None:
            self.probe.settle(timeout=5)

    def clear(self):
        if self.probe is not None:
            self.probe.clear()
        else:
            self.set_text(self.wid, "")

    def reset_to_abc(self):
        """Leaves the server on ABC: the next rows type characters, and a Japanese input source would make them full-width."""
        if self.probe is not None:
            self.probe.set_source("abc")
        else:
            self.mcp.call("key", server=self.srv, window_id=self.wid, chord="eisu")

    def type_text(self, text):
        for ch in text:
            self.press(ch)

    def text(self):
        if self.probe is not None:
            return self.probe.text()
        return self.doc_text(self.wid).translate(QUOTES)

    def tis(self):
        if self.probe is not None:
            return {"abc": "ABC", "japanese": "Japanese"}.get(self.probe.source_mode(), self.probe.source_mode())
        return tis_name(self.ssh("/tmp/dm_hid_tis_read"))

    # -- probes: each returns (effect mark, observed text)
    def spec(self, row):
        return effective_probe(row, self.server_platform)

    def probe_chars(self, row):
        observed, ok, has_expectation = [], True, False
        cases = ansi_cases(self.spec(row)["cases"]) if self.expect_layout == "ansi" else self.spec(row)["cases"]
        for chord, expect in cases:
            self.clear()
            self.sleep(0.3)
            self.press(chord)
            got = self.text()
            observed.append(got)
            if expect is not None:
                has_expectation = True
                ok = ok and got == expect
        return (mark(ok) if has_expectation else UNK), observed

    def probe_ime(self, row):
        probe = self.spec(row)
        if self.probe is not None:
            self.probe.set_source("japanese" if probe["pre"] == "kana" else "abc")
        else:
            self.mcp.call("key", server=self.srv, window_id=self.wid, chord=probe["pre"]).require_ok()
        self.sleep(0.9)
        before = self.tis()
        if before != TIS_STATE[probe["pre"]]:
            return UNK, f"could not set the pre-state ({before})"
        self.press(row_key(row))
        self.sleep(0.6)
        after = self.tis()
        # leave mac-vm on ABC whatever the row did
        self.reset_to_abc()
        self.sleep(0.6)
        return mark(after == probe["expect"]), f"{before} -> {after}"

    def probe_tap_twice(self, row):
        self.press(row_key(row))
        self.sleep(0.3)
        self.press(row_key(row))
        return UNK, "pressed twice (the lock state is restored)"

    def probe_nav(self, row):
        self.clear()
        self.sleep(0.3)
        self.type_text("ab")
        lefts = 2 if self.spec(row)["key"] == "Right" else 1
        for _ in range(lefts):
            self.press("left")
        if self.spec(row)["key"] == "Right":
            self.press("right")
        self.press("x")
        got = self.text()
        return mark(got == "axb"), got

    def probe_shortcut(self, row):
        name, cmd = self.spec(row)["name"], self.cmd
        self.clear()
        self.sleep(0.3)
        if name == "copy_paste":
            self.type_text("78")
            for chord in (f"{cmd}+a", f"{cmd}+c", "right", f"{cmd}+v"):
                self.press(chord)
            got = self.text()
            return mark(got == "7878"), got
        self.type_text("78")        # typed (the caret is at the end); a value set through accessibility leaves it at the start
        self.press(f"{cmd}+left")
        self.press("5")
        if name == "line_start":
            got = self.text()
            return mark(got == "578"), got
        self.press(f"{cmd}+z")
        got = self.text()
        return mark(got == "78"), got

    # -- modifier keys, F keys and the input source shortcut: judged by the key probe's own record of what arrived
    def client_is_windows(self):
        return self.target in WINDOWS_TARGETS

    def swaps_ctrl_and_win(self):
        """A Windows client swaps Ctrl and Win only towards a Mac server (⌘ is Win there); towards a Windows server Ctrl stays Ctrl."""
        return self.client_is_windows() and self.server_platform == "mac"

    def chord_for(self, spec):
        """The Comet chord of a row: `chord_winclient` for a Windows client (Win+Space is what reaches a Mac server as ⌃Space)."""
        if self.swaps_ctrl_and_win() and "chord_winclient" in spec:
            return spec["chord_winclient"]
        return spec["chord"]

    def probe_modifier(self, row):
        """Sends `modifier+a` and reads which modifiers the server's window saw with the key-down of `a`, and that none stays held.
        The expectation depends on the client (a Windows client swaps Ctrl and Win towards a Mac server) and the server (a Windows server's mapping is only
        observed until it is known: `expect_mods_win` null)."""
        if self.probe is None:
            return UNK, NEEDS_PROBE
        spec = self.spec(row)
        expected = spec.get("expect_mods_winclient") if self.swaps_ctrl_and_win() and "expect_mods_winclient" in spec else spec.get("expect_mods")
        self.clear()
        self.sleep(0.3)
        since = self.probe.last_seq()
        self.press(self.chord_for(spec))
        downs = key_downs(self.probe.events(since))
        held = self.probe.mods_held()
        if not downs:
            return (UNK if expected is None else BAD), "no key reached the server's window"
        got = sorted(chord_mods(downs[0]))
        observed = f"mods {got}" + (f", still held {held}" if held else "")
        if expected is None:
            return UNK, observed
        return mark(set(got) == set(expected) and not held), observed

    def regain_focus(self, timeout=3.0):
        """A Mac's system shortcuts (F3 Mission Control, F11 Show Desktop …) can take the focus from the probe: Escape gives it back.
        Returns "" when nothing was wrong, else what happened."""
        if self.probe.status().get("focused", True):
            return ""
        self.press("Escape")
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if self.probe.status().get("focused", True):
                return "focus lost, Escape gave it back"
            time.sleep(0.2)
        return "focus lost and not back"

    def probe_fkeys(self, row):
        """Sends F1 … F12 one at a time; each must arrive as a key-down with its own key code (Mac `keyCode`, Windows `vk`). `after`: a key
        to send after a given F key (`after_win`: only for a Windows server)."""
        if self.probe is None:
            return UNK, NEEDS_PROBE
        spec = self.spec(row)
        field = "keyCode" if self.server_platform == "mac" else "vk"
        missing, notes = [], []
        for key, code in zip(spec["keys"], spec["codes"]):
            since = self.probe.last_seq()
            self.press(key)
            if not any(e.get(field) == code for e in key_downs(self.probe.events(since))):
                missing.append(key)
            follow_up = (spec.get("after") or {}).get(key)
            if follow_up:       # Windows: F10 puts the probe's window into menu mode, which eats the next keys (Escape ends it)
                self.press(follow_up)
            note = self.regain_focus()
            if note:
                notes.append(f"{key}: {note}")
        observed = "all arrived" if not missing else "missing " + ", ".join(missing)
        return mark(not missing), observed + (f" ({'; '.join(notes)})" if notes else "")

    def probe_input_source(self, row):
        """Starts on ABC, sends the chord, reads the server's input source. `expect` null (a Windows server): observed only."""
        spec = self.spec(row)
        self.reset_to_abc()
        self.sleep(0.9)
        before = self.tis()
        if before != "ABC":
            return UNK, f"could not set the pre-state ({before})"
        self.press(self.chord_for(spec))
        self.sleep(0.9)
        after = self.tis()
        self.reset_to_abc()
        self.sleep(0.6)
        if spec.get("expect") is None:
            return UNK, f"{before} -> {after} (observed)"
        return mark(after == spec["expect"]), f"{before} -> {after}"

    # -- the HyperOS exception: Meta must reach the app (docs/ref/android-client.md)
    def ensure_meta_setting(self):
        """android-tablet only: `is_custom_shortcut_effective` must be 0 (HyperOS otherwise swallows every chord with Meta). The OS has
        been seen to put it back to 1 during a run, so it is read and, if needed, set again. Returns True when it had to be reset."""
        if not (self.target == "android-tablet" and self.adb):
            return False
        read = lambda: subprocess.run([self.adb, "-s", self.serial, "shell", "settings", "get", "system", "is_custom_shortcut_effective"],
                                      capture_output=True, text=True).stdout.strip()
        if read() == "0":
            return False
        subprocess.run([self.adb, "-s", self.serial, "shell", "settings", "put", "system", "is_custom_shortcut_effective", "0"], capture_output=True)
        self.meta_resets += 1
        self.t.log("is_custom_shortcut_effective was not 0: set to 0 again")
        return True

    # -- collectors
    def start_android(self, stack):
        listing = subprocess.run([self.adb, "-s", self.serial, "shell", "getevent", "-il"], capture_output=True, text=True).stdout
        node = comet_keyboard_node(listing)
        if not node:
            self.t.check("the Comet's keyboard node is on the device", False, "no input device named Glinet with KEY_A")
            return None
        proc = subprocess.Popen([self.adb, "-s", self.serial, "shell", "getevent", "-lt", node], stdout=subprocess.PIPE, text=True)
        stack.callback(proc.terminate)
        self.t.note("input node", node)
        return proc

    def android_sent_count(self):
        out = subprocess.run([self.adb, "-s", self.serial, "logcat", "-d"], capture_output=True, text=True).stdout
        return len(re.findall(r"hardware key down -> window #\d+ \(stage #\d+\) sent=true", out))

    def start_windows(self, stack, rows):
        from testlib import DesktopTask
        script = (HERE / "hid_rawinput_hook.ps1").read_text(encoding="utf-8").replace("@SECONDS@", str(60 + 40 * len(rows)))
        task = stack.enter_context(DesktopTask(self.windows_host, script, log=self.t.log, time_limit_minutes=2 + (60 + 40 * len(rows)) // 60))
        task.start()
        ok = task.wait("ready.txt", 40)
        self.t.check("the Windows key logger is running", ok)
        return task if ok else None

    def start_recording(self, stack, rows):
        """Asks the client to record its key events (`dm_client_core::key_recording`): the trigger file with an end time by the
        client's own clock, a little longer than the rows take. At the end the trigger goes, the recording is kept as
        client-keys.jsonl in the run's folder and removed from the client."""
        seconds = 120 + 40 * len(rows)
        # A run's own id: a client that never read the last trigger gone (no key in between) still takes this one for another
        # recording when the end time happens to be the same (dm_client_core::key_recording_trigger::TriggerState).
        run_id = uuid.uuid4().hex[:12]
        if self.app_files is not None:
            self.app_files.put(f"{IOS_FOLDER}/{RECORD_FILE}", "")      # an older recording goes first
            self.app_files.put(f"{IOS_FOLDER}/{TRIGGER_FILE}", json.dumps({"until": int(time.time()) + seconds, "id": run_id}))
            stack.callback(self.stop_recording)
            self.sleep(1.5)
            return
        if self.app_shell is not None:
            self.app_shell(f"rm -f files/{RECORD_FILE}")
            now = int(self.app_shell("date +%s").strip())
            self.app_shell(f"sh -c 'cat > files/{TRIGGER_FILE}'", input=json.dumps({"until": now + seconds, "id": run_id}))
            stack.callback(self.stop_recording)
            self.sleep(1.5)
            return
        self.ps(f"{RECORD_FOLDER}; Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $d '{RECORD_FILE}'); "
                f"Set-Content -Encoding ascii -Path (Join-Path $d '{TRIGGER_FILE}') "
                f"-Value ('{{\"until\": ' + ([DateTimeOffset]::UtcNow.ToUnixTimeSeconds() + {seconds}) + ', \"id\": \"{run_id}\"}}')")
        stack.callback(self.stop_recording)
        self.sleep(1.5)       # the client reads the trigger again at most once a second

    def stop_recording(self):
        if self.app_files is not None:
            self.app_files.put(f"{IOS_FOLDER}/{TRIGGER_FILE}", json.dumps({"until": 0}))
            self.sleep(1.5)
            text = self.app_files.get(f"{IOS_FOLDER}/{RECORD_FILE}")
            self.app_files.put(f"{IOS_FOLDER}/{RECORD_FILE}", "")
            self.keep_recording(text, "the iPad client")
            return
        if self.app_shell is not None:
            self.app_shell(f"rm -f files/{TRIGGER_FILE}")
            self.sleep(1.5)
            text = self.app_shell(f"cat files/{RECORD_FILE}")
            self.app_shell(f"rm -f files/{RECORD_FILE}")
            self.keep_recording(text, "the Android client")
            return
        self.ps(f"{RECORD_FOLDER}; Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $d '{TRIGGER_FILE}')")
        self.sleep(1.5)       # a key the client handles meanwhile may still be written
        text = self.ps(f"{RECORD_FOLDER}; $f = Join-Path $d '{RECORD_FILE}'; "
                       f"if (Test-Path $f) {{ Get-Content -Raw -Encoding UTF8 $f; Remove-Item -Force $f }}")
        self.keep_recording(text, "the Windows client")

    def keep_recording(self, text, who):
        path = self.run_dir / "client-keys.jsonl"
        path.write_text(text.strip() + "\n" if text.strip() else "", encoding="utf-8")
        lines = len(text.strip().splitlines()) if text.strip() else 0
        self.t.check(f"{who} recorded its key events (client-keys.jsonl)", lines > 0, f"{lines} line(s)")

    # -- the whole run
    def run(self, rows):
        results = {}
        android = self.target in ANDROID_TARGETS and self.adb
        windows = self.target in WINDOWS_TARGETS and self.windows_host
        with contextlib.ExitStack() as stack:
            proc = self.start_android(stack) if android else None
            task = self.start_windows(stack, rows) if windows else None
            if (windows or android or self.app_files is not None) and self.record:
                self.start_recording(stack, rows)
            if self.probe is None:      # the TIS tool (the key probe reports the input source itself)
                self.ssh("cat > /tmp/dm_hid_tis_read.swift && swiftc -O -o /tmp/dm_hid_tis_read /tmp/dm_hid_tis_read.swift 2>&1 | grep -v warning | head -3",
                         stdin=(HERE / "hid_tis_read.swift").read_text())
                stack.callback(lambda: self.ssh("rm -f /tmp/dm_hid_tis_read /tmp/dm_hid_tis_read.swift"))
            if any(r["probe"]["kind"] == "ime" for r in rows):
                self.press("Convert")            # tells an iPad / Android that this is a Japanese keyboard (半角/全角 needs it)
                self.sleep(0.5)
            self.ensure_meta_setting()
            sent_counts = {}
            for row in rows:
                self.t.phase(f"{row['id']}: {row['pc'] if row['pc'] != '—' else row['mac']}")
                if android:
                    subprocess.run([self.adb, "-s", self.serial, "logcat", "-c"], capture_output=True)
                kind = row["probe"]["kind"]
                if kind in ("shortcut", "modifier", "input_source") and self.ensure_meta_setting():
                    self.t.note(f"{row['id']}: Meta setting was reset by the OS", "set to 0 again before this row")
                try:
                    effect, observed = getattr(self, f"probe_{kind}")(row)
                except TargetMismatch:       # the safety guard: stop typing at once, never go on to the next row
                    raise
                except CometError as e:      # e.g. Lang1 on a Comet without scripts/comet/patch-lang-keys.sh (kvmd answers 400)
                    effect, observed = UNK, f"the Comet could not send {row_key(row)}: {str(e)[:100]}"
                self.sleep(0.4)
                if android:
                    sent_counts[row["id"]] = self.android_sent_count()
                results[row["id"]] = {"effect": effect, "observed": observed}
            self.reset_to_abc()   # leave the server on ABC
            self.sleep(0.8)
            os_tokens, machine_key = None, None
            if proc is not None:
                proc.terminate()
                os_tokens = parse_getevent_downs(proc.stdout.read())
                machine_key = "android"
            elif task is not None:
                directory = pathlib.Path(tempfile.mkdtemp())
                task.fetch(directory)
                log = directory / "keys.log"
                os_tokens = parse_ll_downs(log.read_text(encoding="utf-8-sig") if log.exists() else "")
                (self.run_dir / "keys.log").write_text(log.read_text(encoding="utf-8-sig") if log.exists() else "", encoding="utf-8")
                machine_key = "windows"
        if android:
            self.t.check("the Meta setting stayed 0 (HyperOS did not reset it during the run)", self.meta_resets == 0, f"reset {self.meta_resets} time(s)")
        pointer = 0
        for row in rows:
            r = results[row["id"]]
            os_mark = UNK
            if os_tokens is not None and row.get("os_expect", {}).get(machine_key):
                found, pointer = find_in_order(os_tokens, row["os_expect"][machine_key], pointer)
                os_mark = mark(found)
            client_mark = UNK
            if android and row["id"] in sent_counts:
                client_mark = mark(sent_counts[row["id"]] >= 1)
            r["cell"] = os_mark + client_mark + r["effect"]
            if r["effect"] != UNK:
                self.t.check(f"{row['id']}: {r['cell']}", r["effect"] == OK, f"observed {r['observed']!r}")
            else:
                self.t.log(f"{row['id']}: {r['cell']} (effect not judged) observed {r['observed']!r}")
        return results


def write_result(machine, results, base=ROOT / "docs/tests/key-matrix", today=None, context=None, suffix=""):
    """<machine><suffix>-<day>.json (`-ansi` for a run against the US characters, which the table does not take); a second run of the
    day (e.g. `--rows henkan`) updates its rows and keeps the others."""
    day = today or datetime.date.today().strftime("%Y%m%d")
    base = pathlib.Path(base)
    base.mkdir(parents=True, exist_ok=True)
    path = base / f"{machine}{suffix}-{day}.json"
    rows = {}
    if path.exists():
        rows = json.loads(path.read_text(encoding="utf-8")).get("rows", {})
    rows.update({rid: {"cell": r["cell"], "observed": r["observed"]} for rid, r in results.items()})
    payload = {"machine": machine, "date": day, "rows": rows}
    if context:
        payload["context"] = context        # e.g. the client's keyboard layout setting, which decides the symbols (docs/plan/jis-symbol-keys-20261124.md)
    path.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return path
