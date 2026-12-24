import importlib.util
import pathlib
import subprocess
import sys
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("quiet", ROOT / "scripts" / "quiet.py")
quiet = importlib.util.module_from_spec(spec)
spec.loader.exec_module(quiet)

CARGO = """\
   Compiling x v0.1.0
test a::ok ... ok
test a::bad ... FAILED
test result: FAILED. 10 passed; 1 failed; 2 ignored; 0 measured
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured
thread 'a::bad' panicked at src/a.rs:9:5:
assertion failed: left == right
error: could not compile `x` (lib test)
"""
XCODE = """\
Test Case '-[T t1]' passed (0.1 seconds).
Test Case '-[T t2]' failed (0.2 seconds).
Executed 2 tests, with 1 failure (0 unexpected) in 0.3 (0.4) seconds
/a/b.swift:3: error: boom
** TEST FAILED **
"""


class SummarizerTests(unittest.TestCase):
    def test_cargo_totals_and_failures(self):
        out = quiet.summarize("cargo", CARGO.split("\n"), 101, 15, [], 40)
        self.assertIn("cargo test: 2 suites, 15 passed, 1 failed, 2 ignored", out)
        self.assertIn("FAILED a::bad", out)
        self.assertTrue(any("panicked at" in l for l in out))

    def test_xcodebuild(self):
        out = quiet.summarize("xcodebuild", XCODE.split("\n"), 65, 15, [], 40)
        self.assertIn("** TEST FAILED **", out)
        self.assertTrue(any(l.startswith("Executed 2 tests") for l in out))
        self.assertTrue(any(l.startswith("FAILED Test Case '-[T t2]' failed") for l in out))

    def test_generic_tail_and_cap(self):
        lines = [f"line {i}" for i in range(100)]
        out = quiet.summarize("generic", lines, 1, 3, [], 40)
        self.assertEqual(out, ["line 97", "line 98", "line 99"])
        out = quiet.summarize("generic", lines, 0, 3, [r"line \d$"], 5)
        self.assertEqual(len(out), 6)
        self.assertIn("more lines", out[-1])

    def test_detect_kind(self):
        self.assertEqual(quiet.detect_kind(["cargo", "test"]), "cargo")
        self.assertEqual(quiet.detect_kind(["env", "X=1", "/usr/bin/xcodebuild", "test"]), "xcodebuild")
        self.assertEqual(quiet.detect_kind(["python3", "-m", "unittest", "-v"]), "unittest")
        self.assertEqual(quiet.detect_kind(["./run.sh"]), "generic")


class CommandTests(unittest.TestCase):
    def run_quiet(self, *args):
        tmp = tempfile.mkdtemp()
        log = pathlib.Path(tmp) / "x.log"
        p = subprocess.run([sys.executable, str(ROOT / "scripts" / "quiet.py"), "--log", str(log), *args],
                           capture_output=True, text=True)
        return p, log

    def test_success_prints_one_line_and_logs_everything(self):
        p, log = self.run_quiet("--", sys.executable, "-c", "print('a\\n'*500)")
        self.assertEqual(p.returncode, 0)
        self.assertEqual(len(p.stdout.splitlines()), 1)
        self.assertTrue(p.stdout.startswith("OK"))
        self.assertGreater(len(log.read_text().splitlines()), 400)

    def test_failure_shows_exit_code_and_tail(self):
        p, _ = self.run_quiet("--tail", "2", "--", sys.executable, "-c",
                              "import sys;print('one');print('two');print('three');sys.exit(3)")
        self.assertEqual(p.returncode, 3)
        self.assertIn("FAIL exit 3", p.stdout)
        self.assertIn("three", p.stdout)
        self.assertNotIn("one", p.stdout)

    def test_timeout_is_124_and_shell_mode(self):
        p, log = self.run_quiet("--timeout", "0.5", "-c", "sleep 5")
        self.assertEqual(p.returncode, 124)
        self.assertIn("timeout", log.read_text())

    def test_grep_prints_matches_on_success(self):
        p, _ = self.run_quiet("--grep", "needle", "--", sys.executable, "-c", "print('hay');print('a needle')")
        self.assertIn("a needle", p.stdout)
        self.assertNotIn("hay", p.stdout)


if __name__ == "__main__":
    unittest.main()
