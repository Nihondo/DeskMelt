import json
import pathlib
import sys
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from types import SimpleNamespace
from unittest.mock import patch
from urllib.parse import parse_qs, urlsplit

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from testlib.hidkbd import (CometError, CometKeyboard, TargetMismatch, UnsupportedKey,  # noqa: E402
                            check_target, resolve_key, split_chord)


class FakeKvmd:
    """Records every request; `fail_on` makes the nth key request fail."""

    def __init__(self, keyboard_online=True):
        self.requests = []
        self.fail_key_request = None
        self.fail_key_requests = set()           # several key requests that fail (by their number)
        self.keyboard_online = keyboard_online
        outer = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *a):
                pass

            def _reply(self, status, payload):
                body = payload if isinstance(payload, bytes) else json.dumps(payload).encode()
                self.send_response(status)
                self.end_headers()
                self.wfile.write(body)

            def _handle(self):
                u = urlsplit(self.path)
                q = {k: v[0] for k, v in parse_qs(u.query).items()}
                outer.requests.append((self.command, u.path, q, dict(self.headers)))
                keys = [r for r in outer.requests if r[1].endswith("send_key")]
                if u.path.endswith("send_key") and (outer.fail_key_request == len(keys) or len(keys) in outer.fail_key_requests):
                    return self._reply(500, {"ok": False})
                if u.path == "/api/hid":
                    return self._reply(200, {"ok": True, "result": {"keyboard": {"online": outer.keyboard_online}}})
                if u.path == "/api/streamer/snapshot":
                    return self._reply(200, b"\xff\xd8jpeg")
                return self._reply(200, {"ok": True, "result": {}})

            do_GET = do_POST = _handle

        self.server = HTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def key_events(self):
        return [(r[2]["key"], r[2]["state"]) for r in self.requests if r[1].endswith("send_key")]

    def paths(self):
        return [r[1] for r in self.requests]

    def close(self):
        self.server.shutdown()
        self.server.server_close()


class KeyNameTests(unittest.TestCase):
    def test_aliases_and_letters(self):
        self.assertEqual(resolve_key("hankaku"), "Backquote")
        self.assertEqual(resolve_key("cmd"), "MetaLeft")
        self.assertEqual(resolve_key("w"), "KeyW")
        self.assertEqual(resolve_key("5"), "Digit5")
        self.assertEqual(resolve_key("KanaMode"), "KanaMode")
        self.assertEqual(resolve_key("muhenkan"), "NonConvert")

    def test_unknown_and_lang_keys_are_refused_until_enabled(self):
        with self.assertRaises(UnsupportedKey):
            resolve_key("NoSuchKey")
        with self.assertRaises(UnsupportedKey):
            resolve_key("eisu_apple")
        self.assertEqual(resolve_key("eisu_apple", enable_lang_keys=True), "Lang2")

    def test_split_chord(self):
        self.assertEqual(split_chord("ControlLeft+AltLeft+KeyW"), ["ControlLeft", "AltLeft", "KeyW"])


class KeyboardTests(unittest.TestCase):
    def setUp(self):
        self.kvmd = FakeKvmd()
        self.addCleanup(self.kvmd.close)
        self.slept = []
        self.kb = CometKeyboard(self.kvmd.url, user="u", password="p", sleep=self.slept.append,
                                register_atexit=False)

    def test_chord_presses_in_order_and_releases_in_reverse(self):
        self.kb.chord("ctrl+alt+cmd+left")
        self.assertEqual(self.kvmd.key_events(), [
            ("ControlLeft", "true"), ("AltLeft", "true"), ("MetaLeft", "true"), ("ArrowLeft", "true"),
            ("ArrowLeft", "false"), ("MetaLeft", "false"), ("AltLeft", "false"), ("ControlLeft", "false")])
        self.assertEqual(self.kb._held, [])

    def test_auth_headers_and_events_log(self):
        self.kb.tap("hankaku")
        headers = self.kvmd.requests[0][3]
        self.assertEqual(headers.get("X-KVMD-User"), "u")
        self.assertEqual(headers.get("X-KVMD-Passwd"), "p")
        self.assertEqual([(e["key"], e["state"]) for e in self.kb.events], [("Backquote", "down"), ("Backquote", "up")])
        self.assertEqual(len(self.kb.events_jsonl().splitlines()), 2)

    def test_basic_auth_mode(self):
        kb = CometKeyboard(self.kvmd.url, user="u", password="p", auth="basic", sleep=lambda s: None,
                           register_atexit=False)
        kb.status()
        self.assertTrue(self.kvmd.requests[-1][3]["Authorization"].startswith("Basic "))

    def test_unknown_key_in_chord_sends_nothing(self):
        with self.assertRaises(UnsupportedKey):
            self.kb.chord("ControlLeft+NoSuchKey")
        with self.assertRaises(UnsupportedKey):
            self.kb.type_keys("KeyA eisu_apple")
        self.assertEqual(self.kvmd.requests, [])

    def test_failure_mid_chord_still_releases(self):
        self.kvmd.fail_key_request = 3           # the third key request (the last key's press) fails
        with self.assertRaises(CometError):
            self.kb.chord("ControlLeft+AltLeft+KeyW")
        events = self.kvmd.key_events()
        self.assertIn(("AltLeft", "false"), events)
        self.assertIn(("ControlLeft", "false"), events)

    def test_a_failing_release_does_not_keep_the_modifier_down(self):
        # Review of 2026-11-25: Shift is down, the last key's press fails and so does its release (a Lang key on a Comet that is
        # not patched): Shift must still be let go, and the device's HID reset.
        self.kvmd.fail_key_requests = {2, 3}
        with self.assertRaises(CometError):
            self.kb.chord("ShiftLeft+KeyA")
        self.assertEqual(self.kvmd.key_events()[-1], ("ShiftLeft", "false"))
        self.assertEqual(self.kvmd.paths()[-1], "/api/hid/reset")
        self.assertEqual(self.kb._held, [])

    def test_a_failing_release_after_a_good_chord_is_raised(self):
        self.kvmd.fail_key_requests = {4}        # the second key's release
        with self.assertRaises(CometError):
            self.kb.chord("ShiftLeft+KeyA")
        self.assertIn(("ShiftLeft", "false"), self.kvmd.key_events())
        self.assertEqual(self.kvmd.paths()[-1], "/api/hid/reset")

    def test_context_exit_releases_held_keys_and_resets(self):
        with CometKeyboard(self.kvmd.url, user="u", password="p", sleep=lambda s: None, register_atexit=False) as kb:
            kb.down("ShiftLeft")
            kb.down("KeyA")
        events = self.kvmd.key_events()
        self.assertEqual(events[-2:], [("KeyA", "false"), ("ShiftLeft", "false")])
        self.assertEqual(self.kvmd.paths()[-1], "/api/hid/reset")

    def test_exception_in_with_block_releases(self):
        with self.assertRaises(ValueError):
            with CometKeyboard(self.kvmd.url, user="u", password="p", sleep=lambda s: None,
                               register_atexit=False) as kb:
                kb.down("ControlLeft")
                raise ValueError("boom")
        self.assertEqual(self.kvmd.key_events()[-1], ("ControlLeft", "false"))
        self.assertEqual(self.kvmd.paths()[-1], "/api/hid/reset")

    def test_release_all_reports_errors(self):
        self.kb.down("KeyA")
        self.kvmd.fail_key_request = 2
        with self.assertRaises(CometError):
            self.kb.release_all()
        self.assertEqual(self.kb._held, [])

    def test_unreachable_device_raises_comet_error_and_close_stays_quiet(self):
        kb = CometKeyboard("http://127.0.0.1:1", timeout=1, sleep=lambda s: None, register_atexit=False)
        with self.assertRaises(CometError):
            kb.status()
        self.assertTrue(kb.close())          # returns the errors instead of raising

    def test_https_requires_fingerprint(self):
        with self.assertRaises(CometError):
            CometKeyboard("comet.example", register_atexit=False)

    def test_snapshot_and_status(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            path = self.kb.snapshot(pathlib.Path(d) / "s.jpg")
            self.assertTrue(pathlib.Path(path).read_bytes().startswith(b"\xff\xd8"))
        self.assertTrue(self.kb.status()["keyboard"]["online"])


class TargetTests(unittest.TestCase):
    def test_offline_keyboard_refuses(self):
        kvmd = FakeKvmd(keyboard_online=False)
        self.addCleanup(kvmd.close)
        kb = CometKeyboard(kvmd.url, sleep=lambda s: None, register_atexit=False)
        with self.assertRaises(TargetMismatch):
            kb.expect_target("ipad", confirm=True, online_timeout_s=1.0)
        self.assertEqual([r for r in kvmd.requests if r[1].endswith("send_key")], [])

    def test_wait_online_recovers_after_a_cable_change(self):
        kvmd = FakeKvmd(keyboard_online=False)
        self.addCleanup(kvmd.close)
        kb = CometKeyboard(kvmd.url, sleep=lambda s: setattr(kvmd, "keyboard_online", True), register_atexit=False)
        kb.expect_target("ipad", confirm=True)     # offline at first, online after the first wait
        self.assertEqual(kb.target, "ipad")

    @patch("testlib.hidkbd.device_value", return_value="operator@windows-pc.example")
    def test_windows_target(self, _device_value):
        ok = lambda host, script: "HID\\VID_38EB&PID_0006\\x Glinet Composite Device"
        none = lambda host, script: "USB\\VID_046D&PID_C52B Logitech"
        check_target("windows-pc", ps=ok)
        with self.assertRaises(TargetMismatch):
            check_target("windows-pc", ps=none)

    @patch("testlib.hidkbd.android_serial", return_value="TABLET_SERIAL")
    def test_android_target(self, _android_serial):
        def runner(rc, out):
            return lambda argv, timeout=60: SimpleNamespace(rc=rc, out=out, err="")
        check_target("android-tablet", run=runner(0, 'name: "Glinet Composite Device"'), adb="adb")
        with self.assertRaises(TargetMismatch):
            check_target("android-tablet", run=runner(0, 'name: "gpio-keys"'), adb="adb")
        with self.assertRaises(TargetMismatch):
            check_target("android-tablet", run=runner(1, ""), adb="adb")

    @patch("testlib.hidkbd.device_value", return_value=None)
    def test_windows_without_config_does_not_call_ssh(self, _device_value):
        with self.assertRaisesRegex(TargetMismatch, "windows-pc.ssh"):
            check_target("windows-pc", ps=lambda *_: self.fail("SSH called without a target"))

    def test_mac_target_needs_comet_and_client_in_front(self):
        def runner(front_info):
            def run(argv, timeout=60):
                if argv[0] == "ioreg":
                    return SimpleNamespace(rc=0, out="Glinet Composite Device", err="")
                if argv[:2] == ["lsappinfo", "front"]:
                    return SimpleNamespace(rc=0, out="ASN:0x0-1234:", err="")
                return SimpleNamespace(rc=0, out=front_info, err="")
            return run
        check_target("local-mac", run=runner('"CFBundleIdentifier"="com.dmng.deskmelt.DeskMeltClient"'))
        check_target("local-mac", run=runner('bundleID="com.dmng.deskmelt.DeskMeltClient"'))
        check_target("local-mac", run=runner('bundleID="com.dmng.deskmelt.proxy.0123abcd"'))
        for other in ('"CFBundleIdentifier"="com.apple.Terminal"', 'bundleID="com.dmng.deskmelt.DeskMeltServer"',
                      'bundleID="org.deskmelt.keyprobe"', ''):
            with self.assertRaises(TargetMismatch):
                check_target("local-mac", run=runner(other))

    def test_ipad_needs_confirmation_and_unknown_target_refused(self):
        with self.assertRaises(TargetMismatch):
            check_target("ipad")
        check_target("ipad", confirm=True)
        with self.assertRaises(TargetMismatch):
            check_target("mac-server")


if __name__ == "__main__":
    unittest.main()
