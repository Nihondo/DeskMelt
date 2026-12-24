"""Quiet test reporting: details go to files, the console gets a few lines.

    with Run("g33-example") as t:          # docs/tests/g33-example-<date>/ (run.log, RESULT.json)
        t.phase("start server")
        t.check("listener up", ok, "port 47801")
        t.note("server_pid", 1234)
        t.artifact(png_path)
    # leaving the block prints one PASS/FAIL line (+ failed checks, + log tail on failure)

A prerequisite that is not there (a device not on adb, its Tailscale off) is not a failure: `t.unmet("why")` ends the run as UNMET
with exit code 2, whatever checks came before it.

A script ends with `exit_with(main)`: the process exits with the code of the last run that finished, also when `main` returned early
from inside the `with` block or an exception was recorded as a failed check.
"""
import datetime
import json
import pathlib
import sys
import time
import traceback

ROOT = pathlib.Path(__file__).resolve().parents[2]

# The code of the last run that finished in this process (`exit_with`).
_last_code = None


def exit_with(main):
    """Runs a script's `main` and exits: with the code `main` returned when it is not 0, else with the last run's code (0 passed,
    1 failed, 2 not run; 0 when no run finished)."""
    returned = main()
    if isinstance(returned, int) and returned:
        sys.exit(returned)
    sys.exit(_last_code if _last_code is not None else 0)


class Run:
    def __init__(self, name, base="docs/tests", root=None, date=None, echo_phases=True):
        root = pathlib.Path(root) if root else ROOT
        self.name = name
        self.dir = root / base / f"{name}-{date or datetime.date.today().strftime('%Y%m%d')}"
        self.dir.mkdir(parents=True, exist_ok=True)
        self.log_path = self.dir / "run.log"
        self._log = open(self.log_path, "a", encoding="utf-8")
        self.checks, self.notes, self.artifacts, self.phases = [], {}, [], []
        self.echo_phases = echo_phases
        self.started = time.time()
        self._finished = False
        self._code = None
        self.unmet_reason = None
        self.log(f"=== {name} started {datetime.datetime.now().isoformat(timespec='seconds')}")

    # -- recording -------------------------------------------------------------------------
    def log(self, message):
        self._log.write(str(message).rstrip("\n") + "\n")
        self._log.flush()

    def phase(self, title):
        self.phases.append(title)
        self.log(f"--- [{len(self.phases)}] {title}")
        if self.echo_phases:
            print(f"[{len(self.phases)}] {title}", flush=True)

    def check(self, name, ok, detail=""):
        ok = bool(ok)
        self.checks.append({"name": name, "ok": ok, "detail": str(detail)})
        self.log(f"{'PASS' if ok else 'FAIL'} {name} {detail}")
        if not ok:
            print(f"  FAIL {name}: {str(detail)[:200]}", flush=True)
        return ok

    def note(self, key, value):
        self.notes[key] = value
        self.log(f"note {key} = {value}")

    def artifact(self, path, label=None):
        self.artifacts.append({"path": str(path), "label": label})
        self.log(f"artifact {path} {label or ''}")

    def unmet(self, reason):
        """Marks the run as not run for want of a prerequisite (exit code 2); the caller returns after it."""
        self.unmet_reason = str(reason)
        self.log(f"UNMET {reason}")

    # -- finishing -------------------------------------------------------------------------
    @property
    def failed(self):
        return [c for c in self.checks if not c["ok"]]

    def finish(self, extra=None):
        # Called again (after the `with` block), it gives the first answer: a run with no check stays failed.
        if self._finished:
            return self._code
        self._finished = True
        seconds = time.time() - self.started
        status = "UNMET" if self.unmet_reason else ("PASS" if self.checks and not self.failed else "FAIL")
        result = {"name": self.name, "status": status, "unmet": self.unmet_reason, "seconds": round(seconds, 1),
                  "passed": len(self.checks) - len(self.failed), "failed": len(self.failed),
                  "checks": self.checks, "notes": self.notes, "artifacts": self.artifacts,
                  "phases": self.phases, "finished": datetime.datetime.now().isoformat(timespec="seconds")}
        if extra:
            result.update(extra)
        (self.dir / "RESULT.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
        print(f"{status} {result['passed']}/{len(self.checks)} checks · {seconds:.1f}s · {self.dir}", flush=True)
        if status == "UNMET":
            print(f"  prerequisite not met: {self.unmet_reason}", flush=True)
            self._log.close()
            return self._finished_with(2)
        if status == "FAIL":
            if not self.checks:
                print("  no checks were recorded")
            tail = self.log_path.read_text(encoding="utf-8").splitlines()[-15:]
            print("  --- run.log tail ---")
            for line in tail:
                print("  " + line[:200])
        self._log.close()
        return self._finished_with(0 if status == "PASS" else 1)

    def _finished_with(self, code):
        global _last_code
        self._code = _last_code = code
        return code

    def __enter__(self):
        return self

    def __exit__(self, exc_type, exc, tb):
        if exc_type is not None:
            self.log("EXCEPTION\n" + "".join(traceback.format_exception(exc_type, exc, tb)))
            self.check("no exception", False, f"{exc_type.__name__}: {exc}")
        self.finish()
        return exc_type is not None and not issubclass(exc_type, KeyboardInterrupt)
