"""A real USB keyboard for tests: drives a GL.iNet Comet Q (GL-RMQ1) through its PiKVM-style HTTP API.

The target OS sees a hardware HID keyboard (no LLKHF_INJECTED, a real input device on Android, HID usages
on iPadOS), which software injection cannot give. Plan: docs/done/hid-key-helper-20261124.md.

    from testlib import CometKeyboard
    with CometKeyboard.from_env() as kb:
        kb.expect_target("windows-pc")            # refuses (TargetMismatch) when the Comet is on another machine
        kb.chord("ControlLeft+AltLeft+MetaLeft+ArrowLeft")
        kb.tap("hankaku")                      # Backquote = 半角/全角 on a JIS layout

Configuration (never in the repository): DESKMELT_COMET_HOST (host or URL), DESKMELT_COMET_FINGERPRINT
(SHA-256 of the device certificate, see `scripts/hidkbd.py fingerprint`), DESKMELT_COMET_USER (default admin),
the password in the login Keychain (service `deskmelt-test-comet`, account = user).

Safety: every pressed key is tracked and released when the `with` block ends, on an exception and at
interpreter exit (then `/api/hid/reset`). All names of a chord are checked before the first key goes down.
Not verified against a real device yet: the API shape follows the PiKVM docs (Phase 0 of the plan).
"""
import atexit
import hashlib
import http.client
import json
import os
import re
import ssl
import subprocess
import time
import urllib.parse

from .lab import device_role, device_value

KEYCHAIN_SERVICE = "deskmelt-test-comet"


class CometError(RuntimeError):
    pass


class UnsupportedKey(CometError):
    pass


class TargetMismatch(CometError):
    pass


# The apps of the Mac client: keys go to it or to one of its Dock proxies, never to another DeskMelt app on this Mac
# (DeskMeltServer, a Key Probe) nor to anything else.
DESKMELT_CLIENT_BUNDLE_ID = "com.dmng.deskmelt.DeskMeltClient"
DOCK_PROXY_BUNDLE_PREFIX = "com.dmng.deskmelt.proxy."


def front_bundle_id(info):
    """The bundle ID in the output of `lsappinfo info -only bundleid` (`bundleID="…"` or `"CFBundleIdentifier"="…"`)."""
    match = re.search(r'(?:bundleID|"CFBundleIdentifier")="([^"]*)"', info)
    return match.group(1) if match else None


def is_deskmelt_client(bundle_id):
    return bundle_id == DESKMELT_CLIENT_BUNDLE_ID or bool(bundle_id and bundle_id.startswith(DOCK_PROXY_BUNDLE_PREFIX))


# -- key names ---------------------------------------------------------------------------------
# PiKVM `web_name` = KeyboardEvent.code. JIS rows are the ones in kvmd's keymap.csv (usb usage in comments).
_LETTERS = [f"Key{c}" for c in "ABCDEFGHIJKLMNOPQRSTUVWXYZ"]
_DIGITS = [f"Digit{n}" for n in range(10)]
_FUNCTION = [f"F{n}" for n in range(1, 13)]   # F13..F24 are rejected by the Comet's kvmd (HTTP 400, checked 2026-11-24)
_KEYPAD = ["NumLock", "NumpadDivide", "NumpadMultiply", "NumpadSubtract", "NumpadAdd", "NumpadEnter",
           "NumpadDecimal", "NumpadEqual"] + [f"Numpad{n}" for n in range(10)]
_OTHERS = ["Escape", "Backquote", "Minus", "Equal", "Backspace", "Tab", "BracketLeft", "BracketRight",
           "Enter", "Semicolon", "Quote", "Backslash", "Comma", "Period", "Slash", "Space", "CapsLock",
           "PrintScreen", "ScrollLock", "Pause", "Insert", "Home", "PageUp", "Delete", "End", "PageDown",
           "ArrowRight", "ArrowLeft", "ArrowDown", "ArrowUp", "ContextMenu", "Power",
           "IntlBackslash",  # 0x64
           "IntlRo",         # 0x87
           "KanaMode",       # 0x88 カタカナひらがな
           "IntlYen",        # 0x89
           "Convert",        # 0x8A 変換
           "NonConvert",     # 0x8B 無変換
           "AudioVolumeMute", "AudioVolumeUp", "AudioVolumeDown"]
MODIFIERS = ["ControlLeft", "ShiftLeft", "AltLeft", "MetaLeft", "ControlRight", "ShiftRight", "AltRight", "MetaRight"]
KNOWN_KEYS = frozenset(_LETTERS + _DIGITS + _FUNCTION + _KEYPAD + _OTHERS + MODIFIERS)

# Names that the stock kvmd cannot send: Phase 0-8 adds rows to the device's mappings.py, then
# DESKMELT_COMET_LANG_KEYS=1 (or enable_lang_keys=True) turns them on.
LANG_KEYS = {"Lang1": "0x90", "Lang2": "0x91", "Lang3": "0x92", "Lang4": "0x93", "Lang5": "0x94"}

ALIASES = {
    "hankaku": "Backquote",    # 半角/全角 on a JIS layout
    "hiragana": "KanaMode",    # カタカナひらがな
    "henkan": "Convert",
    "muhenkan": "NonConvert",
    "eisu_pc": "CapsLock",     # 英数 on a PC JIS layout (Shift+CapsLock = CapsLock)
    "ro": "IntlRo",
    "yen": "IntlYen",
    "kana_apple": "Lang1",     # Apple JIS かな
    "eisu_apple": "Lang2",     # Apple JIS 英数
    "ctrl": "ControlLeft", "control": "ControlLeft",
    "shift": "ShiftLeft",
    "alt": "AltLeft", "opt": "AltLeft", "option": "AltLeft",
    "cmd": "MetaLeft", "command": "MetaLeft", "win": "MetaLeft", "meta": "MetaLeft",
    "esc": "Escape", "return": "Enter", "del": "Delete",
    "left": "ArrowLeft", "right": "ArrowRight", "up": "ArrowUp", "down": "ArrowDown",
}


def lang_keys_enabled(flag=None):
    if flag is not None:
        return bool(flag)
    return os.environ.get("DESKMELT_COMET_LANG_KEYS", "") not in ("", "0")


def resolve_key(name, enable_lang_keys=None):
    """An alias, `KeyA`-style web name or single letter/digit -> web_name. Raises UnsupportedKey."""
    raw = str(name).strip()
    if not raw:
        raise UnsupportedKey("empty key name")
    key = ALIASES.get(raw.lower(), raw)
    if len(key) == 1 and key.isalpha():
        key = f"Key{key.upper()}"
    elif len(key) == 1 and key.isdigit():
        key = f"Digit{key}"
    if key in LANG_KEYS:
        if not lang_keys_enabled(enable_lang_keys):
            raise UnsupportedKey(f"{raw}: {key} (usage {LANG_KEYS[key]}) is not in the stock kvmd keymap; "
                                 "patch the Comet with scripts/comet/patch-lang-keys.sh, then set DESKMELT_COMET_LANG_KEYS=1")
        return key
    if key not in KNOWN_KEYS:
        raise UnsupportedKey(f"{raw}: unknown key name {key!r}")
    return key


def split_chord(chord):
    return [p for p in str(chord).split("+") if p.strip()]


# -- connection --------------------------------------------------------------------------------
def keychain_password(user, service=KEYCHAIN_SERVICE):
    p = subprocess.run(["security", "find-generic-password", "-s", service, "-a", user, "-w"],
                       capture_output=True, text=True)
    if p.returncode != 0:
        raise CometError(f"no Keychain item (service {service!r}, account {user!r}); add it with "
                         f"`security add-generic-password -s {service} -a {user} -w`")
    return p.stdout.strip()


def certificate_fingerprint(host, port=443, timeout=8):
    """SHA-256 of the certificate the device presents (for pinning; compare it with the device's own page)."""
    ctx = ssl.create_default_context()
    ctx.check_hostname = False
    ctx.verify_mode = ssl.CERT_NONE
    import socket
    with socket.create_connection((host, port), timeout=timeout) as raw, ctx.wrap_socket(raw, server_hostname=host) as s:
        return hashlib.sha256(s.getpeercert(binary_form=True)).hexdigest()


def _normalize_fp(fp):
    return fp.replace(":", "").strip().lower()


class CometKeyboard:
    def __init__(self, base_url, user="admin", password=None, fingerprint=None, auth="headers",
                 timeout=8, enable_lang_keys=None, sleep=time.sleep, clock_ns=time.monotonic_ns,
                 register_atexit=True):
        if "://" not in base_url:
            base_url = "https://" + base_url
        self.url = urllib.parse.urlsplit(base_url)
        if self.url.scheme == "https" and not fingerprint:
            raise CometError("https needs a pinned certificate fingerprint (DESKMELT_COMET_FINGERPRINT); "
                             "run `scripts/hidkbd.py fingerprint` once and compare it with the device")
        self.user, self.password = user, password
        self.fingerprint = _normalize_fp(fingerprint) if fingerprint else None
        self.auth = auth
        self.timeout = timeout
        self.enable_lang_keys = enable_lang_keys
        self._sleep, self._clock_ns = sleep, clock_ns
        self._held = []          # keys currently down, in press order
        self.events = []         # [{t_ns, key, state}] for the evidence file
        self.target = None
        self._atexit = register_atexit
        if register_atexit:
            atexit.register(self.release_all, quiet=True)

    @classmethod
    def from_env(cls, **kwargs):
        host = os.environ.get("DESKMELT_COMET_HOST")
        if not host:
            raise CometError("DESKMELT_COMET_HOST is not set (see docs/ref/test-environment.md, Comet Q)")
        user = os.environ.get("DESKMELT_COMET_USER", "admin")
        return cls(host, user=user, password=kwargs.pop("password", None) or keychain_password(user),
                   fingerprint=os.environ.get("DESKMELT_COMET_FINGERPRINT"), **kwargs)

    # -- HTTP -----------------------------------------------------------------------------------
    def _connection(self):
        host, port = self.url.hostname, self.url.port
        if self.url.scheme == "http":
            return http.client.HTTPConnection(host, port or 80, timeout=self.timeout)
        ctx = ssl.create_default_context()
        ctx.check_hostname = False
        ctx.verify_mode = ssl.CERT_NONE   # the pin below replaces CA verification
        conn = http.client.HTTPSConnection(host, port or 443, timeout=self.timeout, context=ctx)
        conn.connect()
        seen = hashlib.sha256(conn.sock.getpeercert(binary_form=True)).hexdigest()
        if seen != self.fingerprint:
            conn.close()
            raise CometError(f"certificate fingerprint {seen} does not match the pinned one")
        return conn

    def _headers(self):
        if self.auth == "basic":
            import base64
            token = base64.b64encode(f"{self.user}:{self.password}".encode()).decode()
            return {"Authorization": f"Basic {token}"}
        return {"X-KVMD-User": self.user, "X-KVMD-Passwd": self.password or ""}

    def _request(self, method, path, params=None, raw=False):
        target = path + ("?" + urllib.parse.urlencode(params) if params else "")
        try:
            conn = self._connection()
        except (OSError, http.client.HTTPException, ssl.SSLError) as e:
            raise CometError(f"{method} {path}: cannot connect to the Comet ({e.__class__.__name__}: {e})") from e
        try:
            conn.request(method, target, headers=self._headers())
            resp = conn.getresponse()
            body = resp.read()
        except (OSError, http.client.HTTPException) as e:
            raise CometError(f"{method} {path}: {e}") from e
        finally:
            conn.close()
        if resp.status != 200:
            raise CometError(f"{method} {path}: HTTP {resp.status} {body[:160]!r}")
        if raw:
            return body
        try:
            data = json.loads(body)
        except ValueError as e:
            raise CometError(f"{method} {path}: not JSON: {body[:80]!r}") from e
        if not data.get("ok", False):
            raise CometError(f"{method} {path}: {data}")
        return data.get("result")

    # -- keys -----------------------------------------------------------------------------------
    def _send(self, key, is_down):
        t = self._clock_ns()
        self._request("POST", "/api/hid/events/send_key", {"key": key, "state": "true" if is_down else "false"})
        self.events.append({"t_ns": t, "key": key, "state": "down" if is_down else "up"})

    def down(self, key):
        web = resolve_key(key, self.enable_lang_keys)
        self._send(web, True)
        if web not in self._held:
            self._held.append(web)
        return web

    def up(self, key):
        web = resolve_key(key, self.enable_lang_keys)
        self._send(web, False)
        if web in self._held:
            self._held.remove(web)
        return web

    def tap(self, key, hold_ms=60):
        web = resolve_key(key, self.enable_lang_keys)
        try:
            self.down(web)
            self._sleep(hold_ms / 1000)
        finally:
            self.up(web)

    def hold(self, key, ms):
        """Press, wait, release: the target's own key repeat runs while the key is down."""
        self.tap(key, hold_ms=ms)

    def chord(self, chord, hold_ms=80, gap_ms=20):
        """`ControlLeft+AltLeft+KeyW`: modifiers down in order, the last key down, hold, release in reverse."""
        keys = [resolve_key(k, self.enable_lang_keys) for k in split_chord(chord)]   # validate all first
        if not keys:
            raise UnsupportedKey("empty chord")
        is_pressed_through = False
        try:
            for k in keys:
                self.down(k)
                self._sleep(gap_ms / 1000)
            self._sleep(hold_ms / 1000)
            is_pressed_through = True
        finally:
            # A release that fails (a Lang key on a Comet that is not patched answers HTTP 400) must not keep the others down:
            # every key is let go, and when one still fails the device's HID is reset (review of 2026-11-25).
            failures = []
            for k in reversed(keys):
                try:
                    self.up(k)
                except CometError as e:
                    failures.append(e)
                self._sleep(gap_ms / 1000)
            if failures:
                self.release_all(quiet=True)
                if is_pressed_through:
                    raise failures[0]

    def type_keys(self, sequence, hold_ms=60, gap_ms=40):
        """A list or whitespace separated string of keys/chords, tapped one after another."""
        items = sequence.split() if isinstance(sequence, str) else list(sequence)
        for item in items:                                       # validate everything before sending
            for part in split_chord(item):
                resolve_key(part, self.enable_lang_keys)
        for item in items:
            self.chord(item, hold_ms=hold_ms, gap_ms=gap_ms // 2)
            self._sleep(gap_ms / 1000)

    def release_all(self, quiet=False):
        """Release what we hold (reverse order), then reset the device's HID. Returns the errors seen."""
        errors = []
        for key in reversed(list(self._held)):
            try:
                self._send(key, False)
            except CometError as e:
                errors.append(str(e))
        self._held.clear()
        try:
            self._request("POST", "/api/hid/reset")
        except CometError as e:
            errors.append(str(e))
        if errors and not quiet:
            raise CometError("; ".join(errors))
        return errors

    # -- state ----------------------------------------------------------------------------------
    def status(self):
        return self._request("GET", "/api/hid")

    def snapshot(self, path):
        data = self._request("GET", "/api/streamer/snapshot", raw=True)
        with open(path, "wb") as f:
            f.write(data)
        return path

    def events_jsonl(self):
        return "\n".join(json.dumps(e) for e in self.events) + ("\n" if self.events else "")

    def write_events(self, path):
        with open(path, "w", encoding="utf-8") as f:
            f.write(self.events_jsonl())
        return path

    def wait_online(self, timeout_s=10.0, interval_s=0.5):
        """Poll until the Comet's keyboard is online (it is briefly offline right after a cable change)."""
        keyboard = {}
        for _ in range(max(1, int(timeout_s / interval_s) + 1)):
            keyboard = (self.status() or {}).get("keyboard") or {}
            if keyboard.get("online") is not False:
                return keyboard
            self._sleep(interval_s)
        raise TargetMismatch(f"the Comet reports its keyboard offline for {timeout_s} s: {keyboard}")

    def expect_target(self, target, confirm=False, online_timeout_s=10.0, **checker_kwargs):
        """Verify, before any key goes out, that the Comet is plugged into `target`. Raises TargetMismatch."""
        self.wait_online(online_timeout_s)
        check_target(target, confirm=confirm, **checker_kwargs)
        self.target = target

    def close(self):
        errors = self.release_all(quiet=True)
        if self._atexit:
            atexit.unregister(self.release_all)
        return errors

    def __enter__(self):
        return self

    def __exit__(self, exc_type, exc, tb):
        self.close()
        return False


# -- target checks -----------------------------------------------------------------------------
# What the Comet shows up as on the target. Phase 0 records the real strings (default identity is
# "Glinet Composite Device", 38eb:0006; the Logitech preset is 046d:c526). Override with
# DESKMELT_COMET_IDENTITY (comma separated, matched case-insensitively against the target's device list).
def identity_patterns():
    raw = os.environ.get("DESKMELT_COMET_IDENTITY", "")
    return [p.strip().lower() for p in raw.split(",") if p.strip()] or ["glinet", "gl.inet", "vid_38eb"]


def _has_identity(text):
    low = text.lower()
    return any(p in low for p in identity_patterns())


WINDOWS_TARGETS = ("windows-pc", "windows-vm")
ANDROID_TARGETS = ("android-tablet", "android-handheld")


def android_serial(role):
    return os.environ.get("DESKMELT_ANDROID_SERIAL") or device_value(role, "adb_serial")


def check_target(target, confirm=False, run=None, ps=None, adb=None):
    """`run`, `ps` and `adb` can be replaced in tests; the defaults use testlib.shell."""
    from . import shell
    run = run or shell.run
    role = device_role(target)
    if role in WINDOWS_TARGETS:
        host = device_value(role, "ssh")
        if not host:
            raise TargetMismatch(f"configure {role}.ssh in Config/LiveTest.local.json")
        ps = ps or shell.ps
        out = ps(host,
                 "Get-PnpDevice -PresentOnly | Where-Object { $_.Class -in 'Keyboard','HIDClass','USB' } "
                 "| ForEach-Object { $_.InstanceId + ' ' + $_.FriendlyName }")
        if not _has_identity(out):
            raise TargetMismatch(f"{target}: no Comet device ({', '.join(identity_patterns())}) among its USB/HID devices")
    elif role in ANDROID_TARGETS:
        adb_bin = adb or os.environ.get("ADB", "/opt/homebrew/share/android-commandlinetools/platform-tools/adb")
        serial = android_serial(role)
        if not serial:
            raise TargetMismatch(f"configure {role}.adb_serial in Config/LiveTest.local.json or set DESKMELT_ANDROID_SERIAL")
        r = run([adb_bin, "-s", serial, "shell", "getevent", "-il"], timeout=20)
        if r.rc != 0 or not _has_identity(r.out):
            raise TargetMismatch(f"{target}: no Comet input device in `getevent -il` on {serial}")
    elif role == "local-mac":
        r = run(["ioreg", "-p", "IOUSB", "-l"], timeout=20)
        if r.rc != 0 or not _has_identity(r.out):
            raise TargetMismatch(f"{target}: no Comet device in `ioreg -p IOUSB`")
        front = run(["lsappinfo", "front"], timeout=10)
        if front.rc != 0 or not front.out:
            raise TargetMismatch(f"{target}: cannot tell which app is in front")
        info = run(["lsappinfo", "info", "-only", "bundleid", front.out], timeout=10)
        if info.rc != 0 or not is_deskmelt_client(front_bundle_id(info.out)):
            raise TargetMismatch(f"{target}: the DeskMelt client is not in front ({info.out.strip()})")
    elif role == "ipad":
        if not confirm:
            raise TargetMismatch("ipad cannot be checked from here: pass confirm=True (--confirm-target ipad) "
                                 "once the Comet is on the iPad, then watch the first effect")
    else:
        known = ", ".join(sorted([*WINDOWS_TARGETS, *ANDROID_TARGETS, "local-mac", "ipad"]))
        raise TargetMismatch(f"unknown target {target!r} (known: {known})")
