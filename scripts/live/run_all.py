#!/usr/bin/env python3
"""Run the ready-made live checks against the configured servers and print ONE result table.

  python3 -I scripts/live/run_all.py                 # every check whose server is reachable
  python3 -I scripts/live/run_all.py --list          # what would run
  python3 -I scripts/live/run_all.py --only hover    # checks whose name contains "hover"
  python3 -I scripts/live/run_all.py --server mac-vm  # only that server's checks

Each check is its own script (see scripts/testlib/README.md) and cleans up what it creates. A check
whose server is not configured or does not answer `windows` is SKIPPED (not failed). The table, the
failed check names and one SUMMARY.json (docs/tests/live-suite-<date>/) are the only output; read a
check's own RESULT.json / run.log for details. Exit code 0 only if nothing FAILED or ERRORED.
"""
import argparse
import datetime
import json
import pathlib
import re
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from testlib.lab import device_name, device_role  # noqa: E402

# (name, script, server, extra arguments, why this is a safe default)
CHECKS = [
    ("window_readonly", "window_readonly_check.py", "mac-vm", ["--app", "finder"], "read-only; the user's Finder window is only observed"),
    ("window_readonly_fg", "window_readonly_check.py", "mac-server", ["--app", "finder"], "read-only; observes the user's Finder window on a Mac somebody is working on (no input)"),
    ("finder_navigate", "finder_navigate_check.py", "mac-vm", [], "creates and closes its own Finder window"),
    ("finder_type", "finder_type_check.py", "mac-vm", [], "creates and closes its own Finder window; types into its search field"),
    ("hover_close", "hover_close_check.py", "windows-pc", [], "creates and closes its own Explorer window; only `move`"),
    ("app_dates_fg", "app_dates_check.py", "mac-server", [], "read-only; every listed app has a modifiedAt (G-46)"),
    ("app_dates_win", "app_dates_check.py", "windows-pc", [], "read-only; every listed app with a path ID has a modifiedAt (G-46)"),
    ("video_decode", "video_decode_check.py", "mac-vm", ["--short"], "creates and closes its own Key Probe window; H.264 decoded by ffmpeg, no input"),
    ("video_decode_win", "video_decode_check.py", "windows-pc", ["--short"], "creates and closes its own Key Probe window; H.264 decoded by ffmpeg, no input"),
    ("windows_stream_smoke", "windows_stream_smoke.py", "windows-pc", [], "creates and closes its own Key Probe window; list, one stream, reconnect, the server's log; no input"),
]
# The checks that talk to the server through `RawClient`, not the MCP helper: they take no `--config` / `--binary`
# (review 2b84075..88e8c73, Codex R6).
RAW_CLIENT_SCRIPTS = {"video_decode_check.py", "windows_stream_smoke.py"}
RESULT_LINE = re.compile(r"^(PASS|FAIL) (\d+)/(\d+) checks · ([\d.]+)s · (.+)$")


def parse_result_line(text):
    """The last line a testlib Run prints: returns dict(status, passed, total, seconds, dir) or None."""
    for line in reversed([l for l in text.splitlines() if l.strip()]):
        m = RESULT_LINE.match(line.strip())
        if m:
            return {"status": m.group(1), "passed": int(m.group(2)), "total": int(m.group(3)),
                    "seconds": float(m.group(4)), "dir": m.group(5)}
        if line.startswith(("  ", "[")):
            continue  # phase lines, failed-check lines, log tail
    return None


def select(checks, only=None, server=None):
    role = device_role(server) if server else None
    return [c for c in checks if (not only or only in c[0]) and (not role or c[2] == role)]


def reachable_servers(servers, config=None, binary=None):
    """{server: None if usable else reason}, asking the helper once (`servers`, then `windows`)."""
    from testlib import McpClient, McpError
    client = McpClient([binary] + (["--config", config] if config else []), timeout=45) if binary \
        else McpClient.installed(config=config, timeout=45)
    out = {}
    try:
        with client as mcp:
            configured = {s.get("name") for s in mcp.call("servers").require_ok().data["servers"]}
            for name in servers:
                if name not in configured:
                    out[name] = "not configured"
                    continue
                r = mcp.call("windows", server=name)
                out[name] = None if not r.is_error else r.text.strip().replace("\n", " ")[:80]
    except McpError as e:
        return {name: f"helper unavailable: {e}" for name in servers}
    return out


def run_check(name, script, server, extra, config, binary, timeout):
    argv = [sys.executable, "-I", str(HERE / script), "--server", server] + extra
    uses_mcp = script not in RAW_CLIENT_SCRIPTS
    if config and uses_mcp:
        argv += ["--config", config]
    if binary and uses_mcp:
        argv += ["--binary", binary]
    try:
        p = subprocess.run(argv, capture_output=True, text=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        return {"status": "ERROR", "detail": f"timeout after {timeout}s"}
    parsed = parse_result_line(p.stdout)
    if parsed is None:
        tail = (p.stderr.strip() or p.stdout.strip()).splitlines()[-1:] or ["no output"]
        return {"status": "ERROR", "detail": tail[0][:120]}
    result = dict(parsed)
    result["detail"] = f"{parsed['passed']}/{parsed['total']} checks"
    if parsed["status"] == "FAIL":
        try:
            data = json.loads((pathlib.Path(parsed["dir"]) / "RESULT.json").read_text(encoding="utf-8"))
            result["failed_checks"] = [c["name"] for c in data["checks"] if not c["ok"]]
        except (OSError, ValueError, KeyError):
            result["failed_checks"] = []
    return result


def table(rows):
    cols = ["check", "server", "result", "time", "detail"]
    data = [[r["name"], r["server"], r["status"], f"{r.get('seconds', 0):.1f}s" if r.get("seconds") is not None else "-",
             r.get("detail", "")] for r in rows]
    widths = [max(len(str(x)) for x in [c] + [row[i] for row in data]) for i, c in enumerate(cols)]
    fmt = "  ".join("{:<%d}" % w for w in widths)
    return "\n".join([fmt.format(*cols), fmt.format(*["-" * w for w in widths])] + [fmt.format(*map(str, row)) for row in data])


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--only", help="run checks whose name contains this")
    ap.add_argument("--server", help="run only this server's checks")
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--config")
    ap.add_argument("--binary")
    ap.add_argument("--timeout", type=int, default=240, help="seconds per check (default 240)")
    args = ap.parse_args()
    chosen = select(CHECKS, args.only, args.server)
    if args.list:
        for name, script, role, extra, why in chosen:
            print(f"{name:18s} {device_name(role):10s} {script} {' '.join(extra)}  # {why}")
        return 0
    if not chosen:
        print("no check selected")
        return 1
    status = reachable_servers(sorted({device_name(c[2]) for c in chosen}), args.config, args.binary)
    rows = []
    for name, script, role, extra, _why in chosen:
        server = device_name(role)
        if status[server] is not None:
            rows.append({"name": name, "server": server, "status": "SKIP", "detail": status[server]})
            continue
        print(f"running {name} on {server} ...", file=sys.stderr, flush=True)
        r = run_check(name, script, server, extra, args.config, args.binary, args.timeout)
        r.update(name=name, server=server)
        rows.append(r)
    print(table(rows))
    for r in rows:
        if r.get("failed_checks"):
            print(f"  {r['name']}: failed {', '.join(r['failed_checks'])} ({r.get('dir', '')})")
    out = ROOT / "docs" / "tests" / f"live-suite-{datetime.date.today().strftime('%Y%m%d')}"
    out.mkdir(parents=True, exist_ok=True)
    (out / "SUMMARY.json").write_text(json.dumps({"finished": datetime.datetime.now().isoformat(timespec="seconds"), "rows": rows},
                                                 ensure_ascii=False, indent=2), encoding="utf-8")
    return 1 if any(r["status"] in ("FAIL", "ERROR") for r in rows) else 0


if __name__ == "__main__":
    sys.exit(main())
