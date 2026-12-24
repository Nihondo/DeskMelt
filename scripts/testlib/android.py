"""Driving the Android client over adb for live checks (TEST-EXPANSION Phase 4a).

    device = Android(serial, log=t.log)
    device.restart_app()                       # force-stop, then start with the tutorial off
    device.tap(device.wait_for(r"^mac-vm$"))   # nodes of `uiautomator dump`, a 100 ms press (a plain tap does not reach the
                                               # app on HyperOS)
    lines = device.status_lines()              # the app's one-line states from `logcat -s DeskMelt:I`
    parse_status(lines[-1])["rendered"]

The functions that read the device's text (`parse_nodes`, `parse_status`, `lookup_failed`, `judge_stream`) do not need a device and
are unit-tested in scripts/tests/test_android.py. Moved from docs/tests/android-phase3-live-20261121/live.py (2026-11-21).
The device's serial comes from Config/LiveTest.local.json (`android-tablet`, `android-handheld`: `adb_serial`); a device with a USB
and a TCP transport needs the one asked for, so every call names it."""
import re
import shlex
import subprocess
import time
import xml.etree.ElementTree as ET

ADB = "/opt/homebrew/share/android-commandlinetools/platform-tools/adb"
PACKAGE = "com.dmng.deskmelt.android"
ACTIVITY = f"{PACKAGE}/.MainActivity"
TAG = "DeskMelt"
DUMP = "/sdcard/dm-live.xml"
# What the Rust connection reports when the device cannot resolve a tailnet name: its Tailscale is off (seen 2026-12-12).
LOOKUP_FAILURE = "failed to lookup address information"


class AdbError(RuntimeError):
    pass


def parse_nodes(xml_text):
    """The nodes of a `uiautomator dump`: text, desc, bounds (l, t, r, b), clickable, enabled."""
    out = []
    for n in ET.fromstring(xml_text).iter("node"):
        left, top, right, bottom = map(int, re.findall(r"-?\d+", n.get("bounds") or "[0,0][0,0]"))
        out.append({"text": n.get("text") or "", "desc": n.get("content-desc") or "", "bounds": (left, top, right, bottom),
                    "clickable": n.get("clickable") == "true", "enabled": n.get("enabled") == "true"})
    return out


def matching(nodes, pattern):
    """The nodes whose text or description matches `pattern` (a regular expression)."""
    rx = re.compile(pattern)
    return [n for n in nodes if rx.search(n["text"]) or rx.search(n["desc"])]


_STATE = re.compile(r"^state=(.*?)(?= [A-Za-z]+=|$)")
_FIELD = re.compile(r"(?:^| )([A-Za-z]+)=(\[[^\]]*\]|\S+)")
_NUMBERS = ("windows", "frames", "key", "queued", "rendered", "resets", "keyReq")


def parse_status(line):
    """One state line of the app (ClientViewModel.log) as a dict, or None for another line. Counters are ints; `stream` is the text
    inside its brackets; `state` is "connected", "connecting…", "reconnecting (attempt N)", "failed: <reason>" or "closed"."""
    line = line.split(f"{TAG}: ", 1)[-1].strip()
    state = _STATE.match(line)
    if not state:
        return None
    out = {"state": state.group(1)}
    for key, value in _FIELD.findall(line[state.end():]):
        if key in out:
            continue
        if value.startswith("["):
            value = value[1:-1]
        elif key in _NUMBERS:
            value = int(value) if value.isdigit() else None
        out[key] = value
    return out


def lookup_failed(lines):
    """True when the app could not resolve the server's name: the device's Tailscale is off, a prerequisite and not a failure."""
    return any(LOOKUP_FAILURE in line for line in lines)


def judge_stream(before, during, min_rendered=5):
    """Checks for one stream from the state lines: `before` is the last parsed line before the window was opened (None when there was
    none: the counters start at 0), `during` the parsed lines after it. Returns [(name, ok, detail)]. The counters count every stream of
    the connection, so the stream's own numbers are differences from `before`."""
    base = before or {}
    seen = [s for s in during if s and s.get("state") == "connected"]
    last = seen[-1] if seen else {}

    def grew(key):
        return (last.get(key) or 0) - (base.get(key) or 0)

    decoder = last.get("decoder")
    errors = sorted({s["decoderError"] for s in during if s and s.get("decoderError")})
    first = next((s for s in seen if (s.get("rendered") or 0) > (base.get("rendered") or 0)), None)
    return [
        ("the client stays connected", bool(seen) and all(s.get("state") == "connected" for s in during if s),
         sorted({s.get("state") for s in during if s})),
        ("a stream is shown", bool(last.get("stream")), last.get("stream")),
        ("a decoder runs", bool(decoder) and decoder != "null", decoder),
        ("frames arrive", grew("frames") > 0, f"{grew('frames')} frames"),
        ("pictures are rendered and keep coming", grew("rendered") >= min_rendered,
         f"{grew('rendered')} rendered (at least {min_rendered}), first after {first.get('firstPictureMs') if first else '-'} ms"),
        ("the decoder is not reset", grew("resets") == 0, f"{grew('resets')} resets"),
        ("no decoder error", not errors, errors),
    ]


class Android:
    def __init__(self, serial, log=None, adb=ADB):
        self.serial, self.adb_path = serial, adb
        self.log = log or (lambda m: None)
        # The device's time at `mark_log`: `status_lines` reads from there.
        self.log_since = None

    def adb(self, *args, binary=False, check=True, timeout=60):
        p = subprocess.run([self.adb_path, "-s", self.serial, *map(str, args)], capture_output=True, timeout=timeout)
        self.log(f"adb {' '.join(map(str, args))[:160]} -> {p.returncode}")
        if check and p.returncode:
            raise AdbError(p.stderr.decode(errors="replace")[-600:].strip())
        return p.stdout if binary else p.stdout.decode(errors="replace").strip()

    def sh(self, *args, **kw):
        return self.adb("shell", shlex.join(list(map(str, args))), **kw)

    # -- the device ------------------------------------------------------------------------
    def is_connected(self):
        try:
            return self.adb("get-state", check=False, timeout=15) == "device"
        except (OSError, subprocess.TimeoutExpired):
            return False

    def model(self):
        return self.sh("getprop", "ro.product.model")

    def focused_window(self):
        """The `mCurrentFocus` line of the window manager: names the app in front, or the lock screen."""
        text = self.sh("dumpsys", "window")
        return next((line.strip() for line in text.splitlines() if "mCurrentFocus" in line), "")

    def wake(self):
        self.sh("input", "keyevent", "KEYCODE_WAKEUP")

    def screenshot(self, path):
        path.write_bytes(self.adb("exec-out", "screencap", "-p", binary=True))
        return path

    # -- the app ---------------------------------------------------------------------------
    def restart_app(self, settle=3.0):
        """Stops the app and starts it again with the tutorial off (`--es welcome off`, honoured by debuggable builds)."""
        self.wake()
        self.sh("am", "force-stop", PACKAGE)
        self.sh("am", "start", "-n", ACTIVITY, "--es", "welcome", "off")
        time.sleep(settle)

    def app_in_front(self, timeout=10.0):
        """True once the app has the focus (it can take a few seconds after `am start`); False after `timeout` (a locked screen)."""
        end = time.monotonic() + timeout
        while PACKAGE not in self.focused_window():
            if time.monotonic() > end:
                return False
            time.sleep(0.5)
        return True

    def back(self):
        self.sh("input", "keyevent", "KEYCODE_BACK")

    def mark_log(self):
        """From now on `status_lines` gives the app's lines after this moment. The device's log is not cleared: it holds other
        apps' and other tests' lines too (review 2b84075..88e8c73, Codex R4)."""
        self.log_since = self.sh("date", "+%m-%d %H:%M:%S.000")

    def status_lines(self):
        """The app's info lines since the last `mark_log` (all of them, not only the state lines)."""
        since = ["-T", self.log_since] if self.log_since else []
        return self.adb("logcat", "-d", *since, "-s", f"{TAG}:I").splitlines()

    # -- the screen ------------------------------------------------------------------------
    def nodes(self):
        self.sh("uiautomator", "dump", DUMP)
        return parse_nodes(self.adb("exec-out", "cat", DUMP))

    def screen_size(self, nodes=None):
        """The screen as the app sees it now: the root node's bounds (`wm size` gives the portrait size in landscape too)."""
        root = (nodes or self.nodes())[0]["bounds"]
        return root[2] - root[0], root[3] - root[1]

    def tap(self, node, hold=100):
        left, top, right, bottom = node["bounds"]
        x, y = (left + right) // 2, (top + bottom) // 2
        self.sh("input", "swipe", x, y, x, y, hold)
        return x, y

    def wait_for(self, pattern, timeout=10.0):
        """The first node matching `pattern`, waiting for it to appear; None after `timeout`."""
        end = time.monotonic() + timeout
        while True:
            hits = matching(self.nodes(), pattern)
            if hits or time.monotonic() > end:
                return hits[0] if hits else None
            time.sleep(0.7)

    def find_scrolling(self, pattern, scrolls=6, region=None):
        """The first node matching `pattern`, scrolling the list up (a drag in the screen's middle, or `region`'s) between looks."""
        width, height = self.screen_size()
        left, top, right, bottom = region or (0, 0, width, height)
        x = (left + right) // 2
        for attempt in range(scrolls + 1):
            hits = [n for n in matching(self.nodes(), pattern) if n["bounds"][3] <= bottom - 40]
            if hits:
                return hits[0]
            if attempt < scrolls:
                self.sh("input", "swipe", x, top + (bottom - top) * 3 // 4, x, top + (bottom - top) // 4, 300)
                time.sleep(0.8)
        return None
