"""The harness's side of the Key Probe (G-70 / W-91, docs/ref/keyprobe.md): a text window on macOS or Windows that records every
key and every piece of text it receives, written to files that this module reads (no MCP, no TextEdit).

    probe = MacKeyProbe("run1")            # or WinKeyProbe("run1", host="operator@windows-pc")
    probe.start()                          # builds / uploads, launches, waits for ready.json, checks the self-report
    ... a client opens the window titled probe.title and keys arrive ...
    probe.settle(); probe.text()           # the effect: what the window holds
    probe.clear(); probe.set_source("abc") # numbered commands, answered with an ack
    probe.stop()                           # also on any exit: `ledger.add` was done by start()

`KeyProbe` holds everything that is the same on both platforms; a subclass says how a file is read and written and how the
program is started and removed."""
import hashlib
import json
import math
import pathlib
import subprocess
import time

from .lab import device_name, device_value
from .shell import wait_until

SOURCES = pathlib.Path(__file__).resolve().parents[1] / "live" / "keyprobe"


class ProbeError(RuntimeError):
    pass


def parse_events(text, since=0):
    """The events of an `events.jsonl` text with `seq` greater than `since`. A last line that is not complete yet is left out."""
    events = []
    for line in text.splitlines():
        try:
            event = json.loads(line)
        except ValueError:
            continue
        if event.get("seq", 0) > since:
            events.append(event)
    return events


class KeyProbe:
    platform = ""

    def __init__(self, run_id, ledger=None, log=None):
        self.run_id = run_id
        self.title = f"DM-KEYPROBE-{run_id}"
        self.ready = None
        self.ledger = ledger
        self.log = log or (lambda message: None)
        self._number = 0

    # -- what a subclass supplies
    def _read(self, name):
        """The text of a file of the output folder, "" when it is not there."""
        raise NotImplementedError

    def _write(self, name, text):
        raise NotImplementedError

    def start(self):
        raise NotImplementedError

    def stop(self):
        raise NotImplementedError

    # -- reading
    def read_json(self, name):
        """A file as JSON, None while it is not there or not complete."""
        text = self._read(name)
        if not text.strip():
            return None
        try:
            return json.loads(text)
        except ValueError:
            return None

    def status(self, timeout=5.0):
        return wait_until(lambda: self.read_json("status.json"), timeout=timeout, interval=0.1, what="status.json")

    def text(self):
        return self.status()["text"]

    def selection(self):
        selection = self.status()["selection"]
        return selection["location"], selection["length"]

    def mods_held(self):
        return self.status()["mods"]

    def source_mode(self):
        return self.status()["source"]["mode"]

    def events(self, since=0):
        return parse_events(self._read("events.jsonl"), since)

    def last_seq(self):
        events = self.events()
        return events[-1]["seq"] if events else 0

    # -- waiting
    def wait_ready(self, timeout=60.0):
        """Until ready.json is there. A probe that could not start leaves error.txt (Windows): that is raised at once."""
        def ready():
            data = self.read_json("ready.json")
            if data:
                return data
            error = self._read("error.txt").strip()
            if error:
                raise ProbeError(f"the key probe did not start: {error[:600]}")
            return None
        self.ready = wait_until(ready, timeout=timeout, interval=0.4, what="the key probe's ready.json")
        return self.ready

    def settle(self, quiet=0.3, timeout=5.0):
        """Until no new event came for `quiet` seconds (the key-up of the last key is among them): returns the last `seq`."""
        end = time.monotonic() + timeout
        last = self.last_seq()
        quiet_since = time.monotonic()
        while time.monotonic() < end:
            time.sleep(0.05)
            now = self.last_seq()
            if now != last:
                last, quiet_since = now, time.monotonic()
            elif time.monotonic() - quiet_since >= quiet:
                return last
        raise TimeoutError(f"events did not settle within {timeout}s")

    def wait_source(self, mode, timeout=3.0):
        return wait_until(lambda: self.source_mode() == mode, timeout=timeout, interval=0.1, what=f"input source {mode}")

    # -- commands
    def command(self, cmd, timeout=10.0, **fields):
        """Writes the next numbered command and waits for its ack (no sleeping). Returns its number."""
        self._number += 1
        number = self._number
        self._write(f"cmd-{number:04d}.json", json.dumps({"cmd": cmd, **fields}))
        if cmd != "stop":
            wait_until(lambda: (self.read_json("status.json") or {}).get("ack", 0) >= number, timeout=timeout, interval=0.1,
                       what=f"ack of command {number} ({cmd})")
        return number

    def clear(self):
        self.command("clear")

    def set_source(self, mode, timeout=10.0):
        self.command("source", timeout=timeout, mode=mode)
        self.wait_source(mode)

    # -- the self-report
    def problems(self):
        """What the probe says about itself that makes it unfit for a check (an empty list: fit)."""
        ready = self.ready or {}
        found = []
        if not ready.get("undo"):
            found.append("undo is off")
        if ready.get("richText"):
            found.append("rich text is on")
        if ready.get("platform") == "macos":
            for name, value in (ready.get("typingAids") or {}).items():
                wanted = name == "inlinePredictionOff"
                if value != wanted:
                    found.append(f"typing aid {name} is {value}")
            for name, value in (ready.get("globalDefaults") or {}).items():
                if value:
                    found.append(f"{name} is on")
            modes = {source.get("mode") for source in ready.get("sources", [])}
            for mode in ("abc", "japanese"):
                if mode not in modes:
                    found.append(f"no {mode} input source")
        if ready.get("platform") == "windows" and ready.get("control") != "RICHEDIT50W":
            found.append(f"the control is {ready.get('control')}")
        return found

    def require_fit(self):
        problems = self.problems()
        if problems:
            raise ProbeError("the key probe is not fit for a check: " + "; ".join(problems))

    def opened_log_pattern(self):
        """The text of the server's log that says a client opened a stream on the probe's window (`server_logs` `contains`)."""
        raise NotImplementedError


class MacKeyProbe(KeyProbe):
    platform = "macos"
    AIDS = ["NSAutomaticCapitalizationEnabled", "NSAutomaticPeriodSubstitutionEnabled", "NSAutomaticSpellingCorrectionEnabled",
            "NSAutomaticQuoteSubstitutionEnabled", "NSAutomaticDashSubstitutionEnabled", "NSAutomaticTextCompletionEnabled",
            "NSAutomaticInlinePredictionEnabled"]
    PLIST = """<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>org.deskmelt.keyprobe</string>
<key>CFBundleExecutable</key><string>KeyProbe</string>
<key>CFBundleName</key><string>DeskMelt Key Probe</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
"""

    def __init__(self, run_id, host=None, ledger=None, log=None, deadline=900):
        super().__init__(run_id, ledger, log)
        self.host = host or device_value("mac-vm", "ssh")
        if not self.host:
            raise ProbeError("supply host or configure mac-vm.ssh in Config/LiveTest.local.json")
        self.deadline = deadline
        self.out = f"/tmp/dm-keyprobe-{run_id}"
        self.source = (SOURCES / "KeyProbe.swift").read_text(encoding="utf-8")
        self.app = f"$HOME/Library/Caches/DeskMelt/keyprobe/{hashlib.sha256(self.source.encode()).hexdigest()[:12]}/KeyProbe.app"

    def _ssh(self, command, input=None, timeout=120):
        r = subprocess.run(["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10", "-o", "ControlMaster=auto",
                            "-o", f"ControlPath=/tmp/dm-kp-%C", "-o", "ControlPersist=60", self.host, command],
                           input=input, capture_output=True, text=True, timeout=timeout)
        return r.returncode, r.stdout

    def _read(self, name):
        code, out = self._ssh(f"cat {self.out}/{name} 2>/dev/null", timeout=20)
        return out if code == 0 else ""

    def _write(self, name, text):
        # Written under another name and moved: the probe never sees half of a command.
        self._ssh(f"cat > {self.out}/.{name}.tmp && mv {self.out}/.{name}.tmp {self.out}/{name}", input=text, timeout=20)

    def build(self):
        """The app built on mac-vm (once per source: cached by its hash). A compile error is raised, not left to show up later."""
        code, _ = self._ssh(f'test -x "{self.app}/Contents/MacOS/KeyProbe"', timeout=20)
        if code == 0:
            return
        code, out = self._ssh(
            f'set -e; APP="{self.app}"; rm -rf "$APP"; mkdir -p "$APP/Contents/MacOS"; '
            f'cat > "$APP/Contents/KeyProbe.swift"; cat > "$APP/Contents/Info.plist" <<\'PLIST\'\n{self.PLIST}PLIST\n'
            f'swiftc -O -o "$APP/Contents/MacOS/KeyProbe" "$APP/Contents/KeyProbe.swift" 2>&1 | grep -E "error" | head -5 || true; '
            f'test -x "$APP/Contents/MacOS/KeyProbe" && codesign --force -s - "$APP" 2>&1 | tail -1', input=self.source, timeout=300)
        code, _ = self._ssh(f'test -x "{self.app}/Contents/MacOS/KeyProbe"', timeout=20)
        if code != 0:
            raise ProbeError(f"the key probe did not build on {self.host}: {out.strip()[:600]}")

    def start(self):
        self.build()
        if self.ledger is not None:
            self.ledger.add(f"key probe {self.run_id}", self.cleanup)
        self._ssh(f"rm -rf {self.out}")
        aids = " ".join(f"-{key} NO" for key in self.AIDS)
        code, out = self._ssh(f'open -n "{self.app}" --args --out {self.out} --title {self.title} --deadline {self.deadline} {aids}', timeout=60)
        if code != 0:
            raise ProbeError(f"open failed: {out.strip()[:300]}")
        self.wait_ready()
        self.require_fit()
        return self.ready

    def attach(self):
        """Takes over a probe that an earlier run left running (`--prepare`): its ready.json is read, nothing is started. The
        command numbers go on from what the probe has done."""
        self.ready = self.read_json("ready.json")
        if not self.ready:
            raise ProbeError(f"no key probe is running with the id {self.run_id} on {self.host}")
        self._number = (self.read_json("status.json") or {}).get("ack", 0)
        if self.ledger is not None:
            self.ledger.add(f"key probe {self.run_id}", self.cleanup)
        return self.ready

    def opened_log_pattern(self):
        return f"window {self.ready['windowNumber']}: close button"

    def stop(self):
        if self.ready is None:
            return
        try:
            self.command("stop")
            wait_until(lambda: self._read("done.json").strip(), timeout=10, interval=0.2, what="done.json")
        except Exception as error:  # noqa: BLE001
            self.log(f"stop: {error}")

    def cleanup(self):
        """The program ended (the process by its pid if it did not), the folder gone. The cached build stays."""
        self.stop()
        pid = (self.ready or {}).get("pid")
        if pid:
            self._ssh(f"kill {pid} 2>/dev/null; true", timeout=20)
        self._ssh(f"rm -rf {self.out}", timeout=20)
        self.ready = None


class WinKeyProbe(KeyProbe):
    platform = "windows"

    def __init__(self, run_id, host=None, ledger=None, log=None, layout="ja-JP", deadline=900):
        super().__init__(run_id, ledger, log)
        from .windesk import DesktopTask
        self.host = host or device_value("windows-pc", "ssh")
        if not self.host:
            raise ProbeError("supply host or configure windows-pc.ssh in Config/LiveTest.local.json")
        launcher = (SOURCES / "keyprobe_win.ps1").read_text(encoding="utf-8")
        source = (SOURCES / "KeyProbe.cs").read_text(encoding="utf-8")
        script = launcher.replace("@SOURCE@", source).replace("@TITLE@", self.title).replace("@DEADLINE@", str(deadline)).replace("@LAYOUT@", layout)
        self.task = DesktopTask(self.host, script, log=self.log, time_limit_minutes=math.ceil(deadline / 60) + 2)
        self._entered = False

    def _read(self, name):
        return self.task.read(name)

    def _write(self, name, text):
        self.task.write(name, text)

    def start(self):
        if self.ledger is not None:
            self.ledger.add(f"key probe {self.run_id}", self.cleanup)
        self.task.__enter__()
        self._entered = True
        self.task.start()
        self.wait_ready()
        self.require_fit()
        return self.ready

    def opened_log_pattern(self):
        # The Windows server writes "close button of window 0x<hwnd> found" when a stream starts on the window.
        return f"close button of window 0x{int(self.ready['windowNumber']):x}"

    def stop(self):
        if self.ready is None:
            return
        try:
            self.command("stop")
            wait_until(lambda: self._read("exited.txt").strip(), timeout=15, interval=0.4, what="the probe to exit")
        except Exception as error:  # noqa: BLE001
            self.log(f"stop: {error}")

    def cleanup(self):
        """The window closed and the task and folder removed (`DesktopTask.__exit__` stops the task even if the window stayed)."""
        if self._entered:
            self.stop()
            self.task.__exit__(None, None, None)
            self._entered = False
        self.ready = None


# The servers a probe can run on: (platform, ssh host, host name of the DeskMelt server for a protocol client). The name is the
# MCP server's name too.
SERVERS = {
    device_name(role): (kind, device_value(role, "ssh"), device_value(role, "address"))
    for role, kind in (("mac-vm", "mac"), ("mac-server", "mac"), ("windows-pc", "win"), ("windows-vm", "win"))
}


def probe_for(server, run_id, ledger=None, log=None, *, host=None, **options):
    """The probe class for a server by name (`SERVERS`)."""
    kind, ssh_host, _ = SERVERS[device_name(server)]
    if not (host or ssh_host):
        raise ProbeError(f"supply an SSH host or configure one for {server!r} in Config/LiveTest.local.json")
    return (MacKeyProbe if kind == "mac" else WinKeyProbe)(run_id, host=host or ssh_host, ledger=ledger, log=log, **options)
