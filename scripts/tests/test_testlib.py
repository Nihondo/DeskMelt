import json
import os
import pathlib
import sys
import tempfile
import textwrap
import unittest
from unittest.mock import patch

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from testlib import Ledger, McpClient, McpError, Preserve, Run, run, wait_until  # noqa: E402
from testlib.lab import device_name, device_role, device_value  # noqa: E402
from testlib.shell import q  # noqa: E402

FAKE_SERVER = textwrap.dedent('''
    import base64, json, sys, time
    PNG = base64.b64encode(b"\\x89PNGfake").decode()
    for line in sys.stdin:
        m = json.loads(line)
        if "id" not in m:
            continue
        if m["method"] == "initialize":
            r = {"protocolVersion": "2025-11-25", "capabilities": {}, "serverInfo": {"name": "fake"}}
        elif m["method"] == "tools/list":
            r = {"tools": [{"name": "windows"}, {"name": "screenshot"}]}
        elif m["method"] == "tools/call":
            n = m["params"]["name"]
            if n == "slow":
                time.sleep(3)
            if n == "boom":
                r = {"isError": True, "content": [{"type": "text", "text": "denied"}]}
            elif n == "screenshot":
                r = {"content": [{"type": "text", "text": json.dumps({"shotId": "s1"})},
                                 {"type": "image", "mimeType": "image/png", "data": PNG}]}
            else:
                r = {"content": [{"type": "text", "text": json.dumps({"echo": m["params"]["arguments"]})}]}
        else:
            print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32601, "message": "nope"}}), flush=True)
            continue
        print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}), flush=True)
''')


class LabConfigTests(unittest.TestCase):
    def test_local_device_values_and_aliases(self):
        with tempfile.TemporaryDirectory() as folder:
            config = pathlib.Path(folder, "live.json")
            config.write_text(json.dumps({"windows-pc": {
                "name": "Lab Desktop", "ssh": "operator@windows-pc.example",
            }}), encoding="utf-8")
            with patch.dict(os.environ, {"DESKMELT_LIVE_TEST_CONFIG": str(config)}):
                self.assertEqual(device_name("windows-pc"), "Lab Desktop")
                self.assertEqual(device_role("Lab Desktop"), "windows-pc")
                self.assertEqual(device_value("windows-pc", "ssh"), "operator@windows-pc.example")
                self.assertIsNone(device_value("windows-vm", "ssh"))


class RunTests(unittest.TestCase):
    def test_pass_writes_result_and_prints_one_line(self):
        tmp = tempfile.mkdtemp()
        with Run("demo", root=tmp, date="20260101", echo_phases=False) as t:
            t.phase("a")
            t.check("one", True)
            t.note("k", 1)
        data = json.loads((t.dir / "RESULT.json").read_text())
        self.assertEqual((data["status"], data["passed"], data["failed"]), ("PASS", 1, 0))
        self.assertEqual(data["notes"], {"k": 1})

    def test_failed_check_and_exception_are_failures(self):
        tmp = tempfile.mkdtemp()
        with Run("demo2", root=tmp, date="20260101", echo_phases=False) as t:
            t.check("bad", False, "why")
            raise ValueError("kaput")
        data = json.loads((t.dir / "RESULT.json").read_text())
        self.assertEqual(data["status"], "FAIL")
        self.assertEqual(data["failed"], 2)
        self.assertIn("kaput", (t.dir / "run.log").read_text())

    def test_no_checks_is_not_a_pass(self):
        tmp = tempfile.mkdtemp()
        with Run("demo3", root=tmp, date="20260101", echo_phases=False) as t:
            pass
        self.assertEqual(json.loads((t.dir / "RESULT.json").read_text())["status"], "FAIL")
        # Asked again after the block (a script's `return t.finish()`): still a failure (review 2b84075..88e8c73, agy R2).
        self.assertEqual(t.finish(), 1)

    def test_a_script_exits_with_the_code_of_its_run(self):
        # Codex R5 / agy R2: an early `return` inside the block, a failed check or an exception gives a code that is not 0.
        script = textwrap.dedent('''
            import sys
            sys.path.insert(0, %r)
            from testlib import Run, exit_with
            def main():
                with Run("exit", root=%r, date="20260101", echo_phases=False) as t:
                    if sys.argv[1] == "pass":
                        t.check("one", True)
                    elif sys.argv[1] == "early":
                        if not t.check("one", False):
                            return
                    elif sys.argv[1] == "raise":
                        t.check("one", True)
                        raise ValueError("kaput")
                    elif sys.argv[1] == "unmet":
                        t.unmet("no device")
            exit_with(main)
        ''') % (str(ROOT / "scripts"), tempfile.mkdtemp())
        path = pathlib.Path(tempfile.mkdtemp()) / "script.py"
        path.write_text(script)
        for case, expected in [("pass", 0), ("early", 1), ("raise", 1), ("none", 1), ("unmet", 2)]:
            p = run([sys.executable, "-I", str(path), case], timeout=60)
            self.assertEqual(p.rc, expected, f"{case}: {p.out} {p.err}")


class OwnedTests(unittest.TestCase):
    def test_ledger_cleans_in_reverse_and_continues_after_errors(self):
        order = []
        owned = Ledger()
        owned.add("a", lambda: order.append("a"))
        owned.add("b", lambda: (_ for _ in ()).throw(RuntimeError("x")))
        owned.add("c", lambda: order.append("c"))
        errors = owned.cleanup()
        self.assertEqual(order, ["c", "a"])
        self.assertEqual(len(errors), 1)

    def test_a_failed_cleanup_fails_the_run(self):
        with tempfile.TemporaryDirectory() as root:
            with Run("ledger-cleanup", root=root, echo_phases=False) as t:
                t.check("work", True)
                with Ledger(log=t.log) as owned:
                    owned.add("leftover", lambda: (_ for _ in ()).throw(RuntimeError("still there")))
            self.assertNotEqual(t._code, 0)
            self.assertFalse(t.checks[-1]["ok"])
            self.assertIn("still there", t.checks[-1]["detail"])

    def test_preserve_detects_change(self):
        state = [1, 2]
        keep = Preserve(lambda: list(state))
        self.assertTrue(keep.verify()[0])
        state.append(3)
        ok, before, after = keep.verify()
        self.assertFalse(ok)
        self.assertEqual((before, after), ([1, 2], [1, 2, 3]))


class ShellTests(unittest.TestCase):
    def test_run_and_wait_until(self):
        r = run([sys.executable, "-c", "print('hi')"])
        self.assertEqual((r.rc, r.out), (0, "hi"))
        with self.assertRaises(RuntimeError):
            run([sys.executable, "-c", "import sys;sys.exit(2)"], check=True)
        n = []
        self.assertTrue(wait_until(lambda: n.append(1) or len(n) > 2, timeout=2, interval=0.01))
        with self.assertRaises(TimeoutError):
            wait_until(lambda: False, timeout=0.1, interval=0.01, what="never")
        self.assertEqual(q("a b"), "'a b'")


class McpClientTests(unittest.TestCase):
    def setUp(self):
        d = tempfile.mkdtemp()
        self.script = pathlib.Path(d) / "fake.py"
        self.script.write_text(FAKE_SERVER)
        self.dir = pathlib.Path(d)

    def test_calls_errors_images_and_timeout(self):
        with McpClient([sys.executable, str(self.script)], timeout=5) as mcp:
            self.assertEqual(mcp.tools(), ["windows", "screenshot"])
            r = mcp.call("windows", server="mac-vm")
            self.assertEqual(r.require_ok().data, {"echo": {"server": "mac-vm"}})
            shot = mcp.call("screenshot", window_id=1)
            self.assertEqual(shot.data["shotId"], "s1")
            paths = shot.save_images(self.dir, "shot")
            self.assertEqual(paths[0].read_bytes(), b"\x89PNGfake")
            self.assertIn("[+1 image(s)]", shot.summary())
            with self.assertRaises(McpError):
                mcp.call("boom").require_ok()
            with self.assertRaises(McpError):
                mcp.request("nonsense")
            with self.assertRaises(McpError):
                mcp.call("slow", timeout=0.3)

    def test_server_exit_is_an_error_not_a_hang(self):
        client = McpClient([sys.executable, "-c", "import sys; sys.exit(0)"], timeout=3)
        with self.assertRaises(McpError):
            client.start()
        client.close()


if __name__ == "__main__":
    unittest.main()
