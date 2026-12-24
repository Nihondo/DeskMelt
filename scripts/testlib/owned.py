"""Ownership helpers: undo only what the test created, and prove the originals survived."""
import re

from .shell import ps, q, ssh


class Ledger:
    """Cleanup actions registered as objects are created, undone in reverse order.

        with Ledger(log=t.log) as owned:
            pid = start_fixture()
            owned.add(f"fixture pid {pid}", lambda: kill(pid))
    Failures are collected in `.errors` (cleanup never stops halfway). Given a `Run`'s log (`log=t.log`, as every script does)
    or the run itself (`run=t`), a failed cleanup is also a failed check of that run, so the script does not exit 0 with
    leftovers (review 88e8c73..c31532d, agy R22)."""

    def __init__(self, log=None, run=None):
        self.items, self.errors, self.log = [], [], log or (lambda m: None)
        owner = getattr(log, "__self__", None)
        self.run = run or (owner if callable(getattr(owner, "check", None)) else None)
        if run is not None and log is None:
            self.log = run.log

    def add(self, label, cleanup):
        self.items.append((label, cleanup))
        self.log(f"owned: {label}")
        return label

    def cleanup(self):
        while self.items:
            label, fn = self.items.pop()
            try:
                fn()
                self.log(f"cleaned: {label}")
            except Exception as e:  # noqa: BLE001 - keep cleaning
                self.errors.append(f"{label}: {e}")
                self.log(f"CLEANUP FAILED: {label}: {e}")
        return self.errors

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        errors = self.cleanup()
        if errors and self.run is not None:
            self.run.check("cleanup of what the test created", False, "; ".join(errors))
        return False


class Preserve:
    """Snapshot something that must not change (original server/client PIDs, a config hash...).

        keep = Preserve(lambda: windows_pids("windows-pc", ["deskmelt-server", "deskmelt"]))
        ...
        ok, before, after = keep.verify()"""

    def __init__(self, probe, log=None):
        self.probe, self.log = probe, log or (lambda m: None)
        self.before = probe()
        self.log(f"preserve baseline: {self.before}")

    def verify(self):
        after = self.probe()
        self.log(f"preserve after: {after}")
        return after == self.before, self.before, after


def unix_pids(host, pattern):
    """Sorted PIDs on a Mac/Linux host whose command line matches the regex (pgrep -f)."""
    # `pgrep -f` also matches the ssh shell that carries the pattern: bracket the first character
    if pattern and pattern[0].isalnum():
        pattern = "[" + pattern[0] + "]" + pattern[1:]
    out = ssh(host, f"pgrep -f {q(pattern)} || true", check=False)
    return sorted(int(x) for x in out.split() if re.fullmatch(r"\d+", x))


def windows_pids(host, process_names):
    """Sorted PIDs of Windows processes by name (without .exe), via PowerShell over ssh."""
    names = ",".join("'" + n.replace("'", "''") + "'" for n in process_names)
    out = ps(host, f"(Get-Process -Name {names} -ErrorAction SilentlyContinue).Id -join ' '", check=False)
    return sorted(int(x) for x in out.split() if re.fullmatch(r"\d+", x))
