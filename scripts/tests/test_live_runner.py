import datetime
import importlib.util
import json
import pathlib
import sys
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
spec = importlib.util.spec_from_file_location("run_all", ROOT / "scripts" / "live" / "run_all.py")
run_all = importlib.util.module_from_spec(spec)
spec.loader.exec_module(run_all)


class RunnerTests(unittest.TestCase):
    def test_parse_result_line_takes_the_last_status_line(self):
        out = "[1] a\n  FAIL x: y\nFAIL 3/5 checks · 4.2s · /tmp/run\n  --- run.log tail ---\n  line"
        self.assertEqual(run_all.parse_result_line(out), {"status": "FAIL", "passed": 3, "total": 5, "seconds": 4.2, "dir": "/tmp/run"})
        self.assertEqual(run_all.parse_result_line("PASS 10/10 checks · 3.6s · /x y/z")["dir"], "/x y/z")
        self.assertIsNone(run_all.parse_result_line("Traceback...\nValueError"))

    def test_select(self):
        names = [c[0] for c in run_all.select(run_all.CHECKS, server="mac-vm")]
        self.assertEqual(names, ["window_readonly", "finder_navigate", "finder_type", "video_decode"])
        self.assertEqual([c[0] for c in run_all.select(run_all.CHECKS, only="video")], ["video_decode", "video_decode_win"])
        self.assertEqual([c[0] for c in run_all.select(run_all.CHECKS, server="mac-server")], ["window_readonly_fg", "app_dates_fg"])
        self.assertFalse(any(c[0].startswith(("finder_", "hover")) for c in run_all.select(run_all.CHECKS, server="mac-server")),
                         "no input checks on the Mac somebody is working on")
        self.assertEqual([c[0] for c in run_all.select(run_all.CHECKS, only="hover")], ["hover_close"])
        self.assertEqual([c[0] for c in run_all.select(run_all.CHECKS, server="windows-pc")],
                         ["hover_close", "app_dates_win", "video_decode_win", "windows_stream_smoke"])

    def test_table_has_a_row_per_check(self):
        rows = [{"name": "a", "server": "s", "status": "PASS", "seconds": 1.0, "detail": "2/2 checks"},
                {"name": "b", "server": "t", "status": "SKIP", "detail": "not configured"}]
        text = run_all.table(rows)
        self.assertEqual(len(text.splitlines()), 4)
        self.assertIn("SKIP", text)

    def test_only_the_checks_through_the_mcp_helper_get_its_options(self):
        # Codex R6 / agy R9: the RawClient checks do not take --config / --binary.
        from unittest.mock import patch
        seen = {}

        def fake_run(argv, **_kwargs):
            seen[pathlib.Path(argv[2]).name] = argv
            raise run_all.subprocess.TimeoutExpired(argv, 1)

        with patch.object(run_all.subprocess, "run", fake_run):
            for name, script, server, extra, _why in run_all.CHECKS:
                run_all.run_check(name, script, server, extra, "/tmp/example.json", "/tmp/example", 1)
        for script, argv in seen.items():
            uses_mcp = script not in run_all.RAW_CLIENT_SCRIPTS
            self.assertEqual("--config" in argv and "--binary" in argv, uses_mcp, script)
        self.assertFalse(any("--config" in seen[script] for script in run_all.RAW_CLIENT_SCRIPTS))

    def test_every_check_script_exists(self):
        for _name, script, *_ in run_all.CHECKS:
            self.assertTrue((ROOT / "scripts" / "live" / script).exists(), script)


FAKES = {
    "ok.py": 'print("[1] x")\nprint("PASS 2/2 checks · 0.1s · %(dir)s")',
    "fail.py": ('import json,pathlib\npathlib.Path("%(dir)s").mkdir(exist_ok=True)\n'
                'pathlib.Path("%(dir)s/RESULT.json").write_text(json.dumps({"checks":[{"name":"good","ok":True},{"name":"bad one","ok":False}]}))\n'
                'print("  FAIL bad one: why")\nprint("FAIL 1/2 checks · 0.2s · %(dir)s")\nprint("  --- run.log tail ---")'),
    "crash.py": 'raise ValueError("kaput")',
    "slow.py": 'import time\ntime.sleep(30)',
}


class RunnerEndToEndTests(unittest.TestCase):
    def setUp(self):
        import tempfile
        self.tmp = pathlib.Path(tempfile.mkdtemp())
        for name, body in FAKES.items():
            (self.tmp / name).write_text(body % {"dir": str(self.tmp / "run")})
        self.saved = (run_all.HERE, run_all.ROOT, run_all.CHECKS, run_all.reachable_servers)
        run_all.HERE, run_all.ROOT = self.tmp, self.tmp
        run_all.reachable_servers = lambda servers, config=None, binary=None: {s: (None if s != "down" else "no answer") for s in servers}

    def tearDown(self):
        run_all.HERE, run_all.ROOT, run_all.CHECKS, run_all.reachable_servers = self.saved

    def run_main(self, checks, *argv):
        import contextlib
        import io
        run_all.CHECKS = [(n, s, srv, [], "") for n, s, srv in checks]
        out = io.StringIO()
        old = sys.argv
        sys.argv = ["run_all.py", *argv]
        try:
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
                code = run_all.main()
        finally:
            sys.argv = old
        return code, out.getvalue()

    def test_pass_and_skip_exit_zero(self):
        code, text = self.run_main([("a", "ok.py", "up"), ("b", "ok.py", "down")])
        self.assertEqual(code, 0)
        self.assertIn("PASS", text)
        self.assertIn("SKIP", text)
        self.assertIn("no answer", text)

    def test_fail_error_and_timeout_exit_one_with_reasons(self):
        code, text = self.run_main([("f", "fail.py", "up"), ("c", "crash.py", "up"), ("s", "slow.py", "up")], "--timeout", "2")
        self.assertEqual(code, 1)
        self.assertIn("FAIL", text)
        self.assertIn("failed bad one", text)
        self.assertIn("ERROR", text)
        self.assertIn("kaput", text)
        self.assertIn("timeout after 2s", text)
        summary = json.loads((self.tmp / "docs" / "tests" / f"live-suite-{datetime.date.today().strftime('%Y%m%d')}" / "SUMMARY.json").read_text())
        self.assertEqual([r["status"] for r in summary["rows"]], ["FAIL", "ERROR", "ERROR"])


if __name__ == "__main__":
    unittest.main()
