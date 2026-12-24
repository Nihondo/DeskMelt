#!/usr/bin/env python3
"""G-41, manual lock: with "Keep Screen Unlocked" on, the server must not try to keep the screen awake while it is locked
(it only tries on an unlocked, active, Default desktop), must not die, and must resume after the unlock.

A person locks the machine (Win+L) and unlocks it while this runs; nothing is sent to the machine except the setting's
check box (BM_CLICK, no input). An observer in the interactive session samples once a second: the idle time
(GetLastInputInfo), whether a lock screen is up (LogonUI.exe), and the server's process ID. Phases are found from the
samples:

  before the lock  unlocked, no input: the idle time is reset about every 30 s by the server's idle activity
  locked           >= 45 s with the lock screen up: the idle time only grows (no idle activity is tried)
  after the unlock >= 40 s without input: the idle time is reset by the server again (the activity resumed)

  python3 -I scripts/live/g41_lock_check.py --host operator@windows-vm [--seconds 420]

Needs the server's settings window open (as g41_idle_check.py), no connected client, the person on the console.
"""
import argparse
import datetime
import json
import pathlib
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from testlib import DesktopTask, Ledger, Preserve, Run, ps, windows_pids  # noqa: E402
from g41_idle_check import TOGGLE, TYPES, run_desktop  # noqa: E402

OBSERVE = r"""param($Out)
""" + TYPES + r"""
$seconds=@SECONDS@
$file=Join-Path $Out 'samples.txt'
$start=Get-Date
while(((Get-Date)-$start).TotalSeconds -lt $seconds){
  $t=[int]((Get-Date)-$start).TotalSeconds
  $locked=[bool](Get-Process LogonUI -EA SilentlyContinue)
  $pids=(Get-Process deskmelt-server -EA SilentlyContinue | ForEach-Object { $_.Id }) -join '+'
  [IO.File]::AppendAllText($file, "$t,$([DmG41]::IdleMs()),$([int]$locked),$pids`n")
  Start-Sleep -Milliseconds 1000
}
'ok'|Set-Content (Join-Path $Out 'done.txt')
"""


def analyse(rows):
    """rows: (t, idle_ms, locked, pids). Returns (facts, checks)."""
    locked_idx = [i for i, r in enumerate(rows) if r[2]]
    facts = {"samples": len(rows), "pids": sorted({r[3] for r in rows})}
    if not locked_idx:
        return facts, {"a lock screen was seen": (False, "no LogonUI in any sample: lock the machine during the run")}
    first, last = locked_idx[0], locked_idx[-1]
    before, locked, after = rows[:first], rows[first:last + 1], rows[last + 1:]
    # The last seconds with the lock screen up are the person signing in (their input resets the idle time): they are
    # not the server's activity, so they are left out of the "no activity while locked" check.
    locked_core = locked[:-5]

    def resets(part):
        """Drops of the idle time from > 15 s to < 8 s between consecutive samples (the server's activity)."""
        return sum(1 for a, b in zip(part, part[1:]) if a[1] > 15000 and b[1] < 8000)

    facts.update({
        "before_lock_seconds": len(before), "before_max_idle_s": round(max((r[1] for r in before), default=0) / 1000, 1),
        "before_resets": resets(before),
        "locked_seconds": len(locked), "locked_max_idle_s": round(max(r[1] for r in locked) / 1000, 1),
        "locked_resets_excluding_the_last_5_s": resets(locked_core),
        "after_seconds": len(after), "after_resets": resets(after),
        "after_max_idle_s": round(max((r[1] for r in after), default=0) / 1000, 1),
    })
    checks = {
        "unlocked before the lock for >= 25 s with the server resetting the idle time": (len(before) >= 25 and resets(before) >= 1, str(facts)),
        "locked for >= 45 s": (len(locked) >= 45, f"{len(locked)} s"),
        "no idle activity while locked: the idle time grew past 40 s without a reset": (max(r[1] for r in locked_core) > 40000 and resets(locked_core) == 0, f"max {facts['locked_max_idle_s']} s, resets {resets(locked_core)}"),
        "after the unlock >= 50 s without input and the server resets the idle time again": (len(after) >= 50 and resets(after) >= 1, f"{len(after)} s, resets {resets(after)}"),
        "the server process is the same in every sample": (len(facts["pids"]) == 1 and facts["pids"][0] != "", str(facts["pids"])),
    }
    return facts, checks


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--host", required=True)
    ap.add_argument("--seconds", type=int, default=420)
    ap.add_argument("--port", type=int, default=47800)
    args = ap.parse_args()
    host = args.host
    with Run("g41-lock-windows-vm", date=datetime.date.today().strftime("%Y%m%d")) as t, Ledger(log=t.log) as owned:
        keep = Preserve(lambda: windows_pids(host, ["deskmelt-server"]), log=t.log)
        count = ps(host, f"@(Get-NetTCPConnection -LocalPort {args.port} -State Established -EA SilentlyContinue).Count", log=t.log).strip()
        t.check("no client is connected (a connection keeps the screen awake by itself)", count == "0", f"{count} connection(s)")
        if count != "0":
            return

        def toggle(want):
            ok, text = run_desktop(host, TOGGLE.replace("@WANT@", str(want)), t.log, "toggle.txt", 40)
            t.note(f"toggle_{want}", text)
            return ok and text.endswith(f"after={want} saved_keepsScreenUnlocked={'True' if want else 'False'}"), text

        ok, text = toggle(0)
        t.check("setting is off at the start", ok, text)
        owned.add("server setting off", lambda: toggle(0))
        ok, text = toggle(1)
        t.check("setting switched on (saved)", ok, text)

        t.phase(f"observe {args.seconds} s: lock (Win+L), wait >= 60 s, unlock, then no input for >= 60 s")
        with DesktopTask(host, OBSERVE.replace("@SECONDS@", str(args.seconds)), log=t.log, time_limit_minutes=args.seconds // 60 + 3) as task:
            task.start()
            ok = task.wait("done.txt", args.seconds + 90)
            d = pathlib.Path(tempfile.mkdtemp())
            task.fetch(d)
        t.check("observer finished", ok)
        rows = []
        f = d / "samples.txt"
        for line in (f.read_text(encoding="utf-8-sig").splitlines() if f.exists() else []):
            parts = line.split(",")
            if len(parts) >= 4:
                rows.append((int(parts[0]), int(parts[1]), int(parts[2]), parts[3]))
        (t.dir / "samples.csv").write_text("t,idle_ms,locked,server_pids\n" + "\n".join(",".join(map(str, r)) for r in rows) + "\n")
        facts, checks = analyse(rows)
        t.note("facts", facts)
        for name, (result, detail) in checks.items():
            t.check(name, result, detail)
        t.phase("verify")
        same, before, after = keep.verify()
        t.check("server PID unchanged", same, f"{before} -> {after}")
    sys.exit(1 if t.failed or owned.errors else 0)


if __name__ == "__main__":
    main()
