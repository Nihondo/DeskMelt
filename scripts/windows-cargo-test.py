#!/usr/bin/env python3
"""Runs the Rust workspace's tests on a Windows PC (TEST-EXPANSION Phase 3b): the `cfg(windows)` tests (the Windows server's
loopback session, dm-win, the Windows client) never run on the Mac.

  python3 -I scripts/windows-cargo-test.py                          # the Windows crates, on windows-pc (Config/LiveTest.local.json)
  python3 -I scripts/windows-cargo-test.py --host user@other-pc      # another PC by its SSH destination
  python3 -I scripts/windows-cargo-test.py --workspace               # every crate
  python3 -I scripts/windows-cargo-test.py --worktree                # with the uncommitted changes of tracked files
  python3 -I scripts/windows-cargo-test.py -- --test-threads 1       # arguments after -- go to the test binaries

The committed tree (`git archive HEAD`: uncommitted changes are not tested; with `--worktree`, the tracked files as they are
now, through `git stash create`, which leaves the working tree and the stash list alone; untracked files are not sent) goes to %LOCALAPPDATA%\\DeskMelt\\cargo-src on the PC,
outside Dropbox, replacing the last copy; cargo builds into %LOCALAPPDATA%\\DeskMelt\\cargo (the CLAUDE.md rule), which is kept
between runs so that a second run only rebuilds what changed. `--lib --bins --tests`: the git-ignored examples of a local
checkout are not in the archive anyway. It runs over SSH, in session 0: a test that needs the signed-in desktop or the user's
credential store can fail there for that reason alone; such failures are listed for a person to sort, not hidden.
Prints one line (built / passed / failed / ignored per crate); the full output and RESULT.json go to
docs/tests/windows-cargo-test-<host>-<date>/ (`-worktree` appended with `--worktree`)."""
import argparse
import datetime
import json
import pathlib
import re
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from testlib import ps, run  # noqa: E402
from testlib.lab import device_value  # noqa: E402

WINDOWS_CRATES = ["deskmelt-server-win", "dm-win", "deskmelt-client-win", "deskmelt-input-service"]
RESULT = re.compile(r"test result: (\w+)\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out")
RUNNING = re.compile(r"^\s*Running (?:unittests )?(\S+) \(([^)]+)\)")
FAILED_TEST = re.compile(r"^test (\S+) \.\.\. FAILED")


def summarize(text):
    """Per test binary: its source, passed / failed / ignored, the failed tests; and the compile errors."""
    binaries, current = [], None
    for line in text.splitlines():
        m = RUNNING.match(line)
        if m:
            current = {"source": m.group(1), "binary": m.group(2).replace("\\", "/").rsplit("/", 1)[-1],
                       "passed": 0, "failed": 0, "ignored": 0, "failedTests": []}
            binaries.append(current)
            continue
        m = FAILED_TEST.match(line)
        if m and current is not None:
            current["failedTests"].append(m.group(1))
            continue
        m = RESULT.search(line)
        if m and current is not None:
            current.update(passed=int(m.group(2)), failed=int(m.group(3)), ignored=int(m.group(4)))
    errors = [line for line in text.splitlines() if line.startswith("error") and "test failed" not in line]
    return binaries, errors


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--host", default=device_value("windows-pc", "ssh"),
                    help="the PC's SSH destination (default: windows-pc's in Config/LiveTest.local.json)")
    ap.add_argument("--workspace", action="store_true", help="every crate, not only the Windows ones")
    ap.add_argument("--worktree", action="store_true", help="send the uncommitted changes of tracked files too")
    ap.add_argument("--timeout", type=int, default=3600, help="seconds for the build and the tests")
    ap.add_argument("test_args", nargs="*", help="after --: arguments for the test binaries")
    args = ap.parse_args()
    if not args.host:
        ap.error("give --host or configure windows-pc's ssh in Config/LiveTest.local.json")
    head = run(["git", "-C", str(ROOT), "rev-parse", "--short", "HEAD"]).out
    dirty = bool(run(["git", "-C", str(ROOT), "status", "--porcelain", "--", "Apps/DeskMeltRust", "Packages"]).out)
    # `git stash create` prints nothing when nothing tracked has changed.
    tree = (run(["git", "-C", str(ROOT), "stash", "create"]).out.strip() if args.worktree else "") or "HEAD"
    tested_dirty = dirty and tree == "HEAD"
    suffix = "-worktree" if args.worktree else ""
    out_dir = ROOT / "docs/tests" / f"windows-cargo-test-{args.host.split('@')[-1]}-{datetime.date.today():%Y%m%d}{suffix}"
    out_dir.mkdir(parents=True, exist_ok=True)
    started = time.monotonic()

    with tempfile.TemporaryDirectory() as folder:
        archive = pathlib.Path(folder) / "deskmelt-src.tar"
        # A failed archive, copy or extraction stops here: the tests must not run on an older tree (agy R11).
        run(["git", "-C", str(ROOT), "archive", "--format=tar", "-o", str(archive), tree], check=True)
        ps(args.host, "New-Item -ItemType Directory -Force (Join-Path $env:LOCALAPPDATA 'DeskMelt') | Out-Null", timeout=60)
        run(["scp", "-q", "-o", "BatchMode=yes", str(archive), f"{args.host}:AppData/Local/DeskMelt/deskmelt-src.tar"], timeout=300,
            check=True)
    ps(args.host, "$ErrorActionPreference = 'Stop'; $base = Join-Path $env:LOCALAPPDATA 'DeskMelt'; $src = Join-Path $base 'cargo-src'; "
                  "if (Test-Path $src) { Remove-Item -Recurse -Force $src }; New-Item -ItemType Directory $src | Out-Null; "
                  "tar -xf (Join-Path $base 'deskmelt-src.tar') -C $src; $code = $LASTEXITCODE; "
                  "Remove-Item -Force (Join-Path $base 'deskmelt-src.tar'); if ($code -ne 0) { throw \"tar exited $code\" }",
       timeout=300)

    # The arguments go into a cmd line inside PowerShell: only test names and plain options are taken (agy R11).
    unsafe = [arg for arg in args.test_args if not re.fullmatch(r"[\w:.=/-]+", arg)]
    if unsafe:
        sys.exit(f"test arguments may hold letters, digits and _ : . = / - only: {unsafe}")
    packages = "--workspace" if args.workspace else " ".join(f"-p {c}" for c in WINDOWS_CRATES)
    extra = (" -- " + " ".join(args.test_args)) if args.test_args else ""
    # cargo writes its progress to stderr: both streams go to one file, read back afterwards (the output is long).
    script = ("$base = Join-Path $env:LOCALAPPDATA 'DeskMelt'; $env:CARGO_TARGET_DIR = Join-Path $base 'cargo'; "
              "$env:CARGO_TERM_COLOR = 'never'; Set-Location (Join-Path $base 'cargo-src\\Apps\\DeskMeltRust'); "
              f"cmd /c \"cargo test {packages} --lib --bins --tests --no-fail-fast{extra} > ..\\..\\cargo-test.log 2>&1\"; "
              "\"exit $LASTEXITCODE\"")
    status = ps(args.host, script, timeout=args.timeout, check=False)
    log = ps(args.host, "Get-Content -Raw -Encoding UTF8 (Join-Path $env:LOCALAPPDATA 'DeskMelt\\cargo-src\\cargo-test.log')",
             timeout=120, check=False)
    (out_dir / "cargo.log").write_text(log, encoding="utf-8")
    binaries, errors = summarize(log)
    result = {"host": args.host, "commit": head, "worktree": tree != "HEAD", "uncommittedRustChanges": dirty, "packages": packages, "exit": status.strip(),
              "seconds": round(time.monotonic() - started), "binaries": binaries, "compileErrors": errors[:40],
              "passed": sum(b["passed"] for b in binaries), "failed": sum(b["failed"] for b in binaries),
              "ignored": sum(b["ignored"] for b in binaries)}
    (out_dir / "RESULT.json").write_text(json.dumps(result, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    failed = [f"{b['binary']}: {', '.join(b['failedTests'])}" for b in binaries if b["failed"]]
    print(f"{'PASS' if status.strip() == 'exit 0' else 'FAIL'} {result['passed']} passed, {result['failed']} failed, "
          f"{result['ignored']} ignored in {len(binaries)} test binaries · {result['seconds']}s · {head}"
          f"{' + uncommitted changes' if tree != 'HEAD' else ''}"
          f"{' (uncommitted Rust changes not tested)' if tested_dirty else ''} · {out_dir}")
    for line in failed + errors[:10]:
        print(f"  {line[:300]}")
    sys.exit(0 if status.strip() == "exit 0" else 1)


if __name__ == "__main__":
    main()
