#!/usr/bin/env python3
"""Run a command quietly: the full output goes to a log file, only a short summary is printed.

Long build/test output costs model tokens on every later turn. Run noisy commands through this
wrapper and read the log file only when the summary is not enough.

  scripts/quiet.py -- cargo test --locked -p dm-core
  scripts/quiet.py -- xcodebuild -project DeskMelt.xcodeproj -scheme DeskMeltClient test
  scripts/quiet.py --grep 'TIMEOUT|stuck' --tail 30 -- ./some-script.sh
  scripts/quiet.py -c 'cd Apps/DeskMeltRust && cargo clippy --all-targets 2>&1'   # shell string

Output (always starts with one status line; the exit code of the command is passed through):
  OK   exit 0 · 38.2s · 2412 lines · log: ~/Library/Caches/DeskMelt/quiet-logs/<time>-<name>.log
  FAIL exit 101 · ...
    cargo test: 3 suites, 258 passed, 2 failed, 1 ignored
    FAILED dm_core::notification::tests::x
    ...
Kinds are detected from the command (cargo, xcodebuild, swift, unittest, pytest); anything else is
"generic" (last --tail lines on failure, plus lines matching --grep). Python 3.9+, standard library only.
"""
import argparse
import datetime
import os
import pathlib
import re
import shlex
import signal
import subprocess
import sys
import time

LOG_DIR = pathlib.Path(os.environ.get("DESKMELT_QUIET_LOGS", "~/Library/Caches/DeskMelt/quiet-logs")).expanduser()
KINDS = ("cargo", "xcodebuild", "swift", "unittest", "pytest")


def detect_kind(argv):
    for token in argv[:8]:
        name = pathlib.Path(token).name
        if name in ("cargo", "xcodebuild", "swift", "pytest"):
            return name
        if name == "unittest":
            return "unittest"
    return "generic"


def _unique(seq, limit):
    seen, out = set(), []
    for item in seq:
        if item not in seen:
            seen.add(item)
            out.append(item)
        if len(out) >= limit:
            break
    return out


def _block(lines, index, count):
    return [lines[index].rstrip()] + [l.rstrip() for l in lines[index + 1:index + 1 + count] if l.strip()]


def summarize_cargo(lines, rc):
    out = []
    suites = passed = failed = ignored = 0
    for l in lines:
        m = re.match(r"test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored", l)
        if m:
            suites += 1
            passed += int(m.group(1))
            failed += int(m.group(2))
            ignored += int(m.group(3))
    if suites:
        out.append(f"cargo test: {suites} suites, {passed} passed, {failed} failed, {ignored} ignored")
    names = _unique((m.group(1) for l in lines for m in [re.match(r"test (\S+) \.\.\. FAILED", l)] if m), 15)
    out += [f"FAILED {n}" for n in names]
    panics = [i for i, l in enumerate(lines) if "panicked at" in l]
    for i in panics[:4]:
        out += ["  " + x for x in _block(lines, i, 1)]
    errors = [i for i, l in enumerate(lines) if re.match(r"error(\[E\d+\])?: ", l)
              and "could not compile" not in l and "aborting due to" not in l]
    for i in errors[:3]:
        out += _block(lines, i, 6)
    if len(errors) > 3:
        out.append(f"(+{len(errors) - 3} more errors)")
    warns = _unique((l.rstrip() for l in lines if l.startswith("warning: ")
                     and "generated" not in l and "build failed" not in l), 5)
    if warns:
        out.append("warnings: " + " | ".join(w[9:100] for w in warns))
    out += [l.rstrip() for l in lines if l.startswith("error: could not compile")][:3]
    return out


def summarize_xcodebuild(lines, rc):
    out = []
    for l in lines:
        if l.startswith("** ") and l.rstrip().endswith("**"):
            out.append(l.strip())
    executed = [l.strip() for l in lines if re.search(r"Executed \d+ tests?, with \d+ failures?", l)]
    if executed:
        out.append(executed[-1])
    failed_cases = _unique((l.strip() for l in lines if re.search(r"Test Case '.*' failed", l)), 15)
    out += ["FAILED " + re.sub(r" \([\d.]+ seconds\)", "", f) for f in failed_cases]
    errors = _unique((l.strip() for l in lines if re.search(r"\berror: ", l)), 12)
    out += errors
    return out


def summarize_swift(lines, rc):
    out = []
    executed = [l.strip() for l in lines if re.search(r"Executed \d+ tests?, with \d+ failures?", l)]
    if executed:
        out.append(executed[-1])
    out += [l.strip() for l in lines if re.search(r"Test run with \d+ tests?", l)][-1:]
    out += _unique((l.strip() for l in lines if l.lstrip().startswith("✘") or re.search(r"Test Case '.*' failed", l)), 15)
    out += _unique((l.strip() for l in lines if re.search(r"\berror: ", l)), 12)
    return out


def summarize_unittest(lines, rc):
    out = [l.strip() for l in lines if re.match(r"Ran \d+ tests?", l)][-1:]
    out += [l.strip() for l in lines if re.match(r"(OK|FAILED)\b", l)][-1:]
    out += _unique((l.strip() for l in lines if re.match(r"(FAIL|ERROR): ", l)), 15)
    return out


def summarize_pytest(lines, rc):
    out = [l.strip() for l in lines if re.search(r"\d+ (passed|failed|error)", l) and l.startswith("=")][-1:]
    out += _unique((l.strip() for l in lines if re.match(r"(FAILED|ERROR) ", l)), 15)
    return out


SUMMARIZERS = {"cargo": summarize_cargo, "xcodebuild": summarize_xcodebuild, "swift": summarize_swift,
               "unittest": summarize_unittest, "pytest": summarize_pytest}


def summarize(kind, lines, rc, tail, greps, max_lines):
    out = SUMMARIZERS[kind](lines, rc) if kind in SUMMARIZERS else []
    for pattern in greps:
        rx = re.compile(pattern)
        hits = [l.rstrip() for l in lines if rx.search(l)]
        out += hits[:20]
        if len(hits) > 20:
            out.append(f"(+{len(hits) - 20} more lines match {pattern!r})")
    if rc != 0 and not out:
        out = [l.rstrip() for l in lines[-tail:] if l.strip()]
    if len(out) > max_lines:
        extra = len(out) - max_lines
        out = out[:max_lines] + [f"(+{extra} more lines in the log)"]
    return out


def log_path(argv, explicit):
    if explicit:
        p = pathlib.Path(explicit).expanduser()
    else:
        slug = re.sub(r"[^A-Za-z0-9]+", "-", " ".join(pathlib.Path(a).name for a in argv[:3])).strip("-")[:40] or "cmd"
        p = LOG_DIR / f"{datetime.datetime.now().strftime('%Y%m%d-%H%M%S-%f')}-{slug}.log"
    p.parent.mkdir(parents=True, exist_ok=True)
    return p


def run_command(argv, shell, log, timeout):
    """Run with all output in `log`; returns (exit code, seconds). 124 means timeout."""
    start = time.monotonic()
    with open(log, "wb") as f:
        f.write(("$ " + (argv if shell else shlex.join(argv)) + "\n").encode("utf-8"))
        f.flush()
        proc = subprocess.Popen(argv, shell=shell, stdout=f, stderr=subprocess.STDOUT,
                                stdin=subprocess.DEVNULL, start_new_session=True)
        try:
            rc = proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            os.killpg(proc.pid, signal.SIGTERM)
            try:
                proc.wait(5)
            except subprocess.TimeoutExpired:
                os.killpg(proc.pid, signal.SIGKILL)
                proc.wait()
            f.write(f"\n[quiet] killed after {timeout}s timeout\n".encode("utf-8"))
            rc = 124
    return rc, time.monotonic() - start


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("-c", dest="shell_cmd", help="run this string through the shell instead of a command after --")
    ap.add_argument("--kind", choices=("auto",) + KINDS + ("generic",), default="auto")
    ap.add_argument("--log", help="log file path (default: ~/Library/Caches/DeskMelt/quiet-logs/<time>-<name>.log)")
    ap.add_argument("--tail", type=int, default=15, help="lines shown on failure when nothing was extracted (default 15)")
    ap.add_argument("--grep", action="append", default=[], metavar="REGEX", help="also print matching lines (repeatable)")
    ap.add_argument("--max-lines", type=int, default=40, help="cap on printed summary lines (default 40)")
    ap.add_argument("--timeout", type=float, help="kill the command after this many seconds (exit 124)")
    ap.add_argument("--show-passing", action="store_true", help="print the summary on success too")
    ap.add_argument("command", nargs=argparse.REMAINDER)
    args = ap.parse_args(argv)
    cmd = args.command[1:] if args.command[:1] == ["--"] else args.command
    if args.shell_cmd:
        run_argv, shell = args.shell_cmd, True
        kind_argv = shlex.split(args.shell_cmd) if args.shell_cmd.strip() else []
    elif cmd:
        run_argv, shell, kind_argv = cmd, False, cmd
    else:
        ap.error("give a command after -- or use -c")
    kind = detect_kind(kind_argv) if args.kind == "auto" else args.kind
    log = log_path(kind_argv or ["cmd"], args.log)
    rc, seconds = run_command(run_argv, shell, log, args.timeout)
    lines = log.read_text(encoding="utf-8", errors="replace").split("\n")
    body = lines[1:]  # the first log line is the command itself: never search or summarize it
    status = "OK  " if rc == 0 else "FAIL"
    print(f"{status} exit {rc} · {seconds:.1f}s · {len(lines)} lines · log: {log}")
    if rc != 0 or args.show_passing or args.grep:
        for line in summarize(kind, body, rc, args.tail, args.grep, args.max_lines):
            print("  " + line)
    elif kind in SUMMARIZERS:
        # one-line totals are cheap and useful even when everything passed
        for line in summarize(kind, body, rc, args.tail, [], 3)[:1]:
            print("  " + line)
    return rc


if __name__ == "__main__":
    sys.exit(main())
