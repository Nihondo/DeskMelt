#!/usr/bin/env python3
"""The Key Probe contract check (G-70 / W-91): the same scripted keys, sent through the protocol the way a client sends them (no real
keyboard, no client app), into the Key Probe window of a Mac or a Windows server; what is compared is the EFFECT after each step
(the text, the input source, the modifiers still held), the same on both.

  python3 -I scripts/live/keyprobe_contract.py --server mac-vm          # Mac probe (macOS, `open -n` over ssh)
  python3 -I scripts/live/keyprobe_contract.py --server windows-pc        # Windows probe (DesktopTask), ja-JP layout
  python3 -I scripts/live/keyprobe_contract.py --server windows-vm

The probe is started here and stopped on any exit (Ledger); only the window it made is touched. The keys are the wire's: ⌘ goes to a
Windows server as Ctrl. Steps: plain keys, select all / copy / paste / undo, a cursor key, the input source with 英数 / かな, and
after every step no modifier is held. `--wrong` adds a step whose expectation is wrong on purpose: it passes only if the effect differs.
Evidence: docs/tests/keyprobe-contract-<server>-<date>/ (RESULT.json, events.jsonl)."""
import argparse
import pathlib
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[0]))
from testlib import Ledger, RawClient, Run  # noqa: E402
from testlib.keyprobe import SERVERS, probe_for  # noqa: E402
from testlib.lab import device_name  # noqa: E402
from testlib import rawclient as keys  # noqa: E402

def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", required=True, type=device_name, choices=sorted(SERVERS))
    ap.add_argument("--wrong", action="store_true", help="also run a step with a wrong expectation: the run must record a failure of it")
    args = ap.parse_args()
    raw_host = SERVERS[args.server][2]
    if not (raw_host and SERVERS[args.server][1]):
        ap.error("configure the server's address and SSH host in Config/LiveTest.local.json")
    with Run(f"keyprobe-contract-{args.server}") as t, Ledger(log=t.log) as owned:
        t.phase("the probe")
        run_id = time.strftime("%H%M%S")
        probe = probe_for(args.server, run_id, ledger=owned, log=t.log)
        ready = probe.start()
        t.check("the probe is up and fit for a check", True, f"{ready.get('platform')} window {ready.get('windowNumber')}")
        t.note("ready", {k: v for k, v in ready.items() if k not in ("sources",)})
        raw = RawClient(raw_host, name="keyprobe-contract")
        owned.add("protocol connection", raw.close)
        t.phase("open the window")
        opened = raw.open_window(probe.title, timeout=30)
        t.check("the server lists the probe window and a stream opens", opened is not None, probe.title)
        if opened is None:
            return
        stream, _window = opened
        t.check("the probe's window is the focused one", probe.status().get("focused") is True)

        def step(name, action, expected, read=lambda: probe.text(), must_differ=False):
            """One step: its effect (what `read` gives after the events settled) is `expected` and no modifier is held."""
            action()
            probe.settle()
            got = read()
            held = probe.mods_held()
            if must_differ:   # a wrong expectation: the check passes only if the effect is NOT that
                t.check(f"{name}: the effect is not {expected!r} (the check can fail)", got != expected, f"got {got!r}")
            else:
                t.check(f"{name}: {expected!r}", got == expected, f"got {got!r}")
            t.check(f"{name}: no modifier is held", held == [], f"held {held}")

        def source_after(mode):
            def read():
                probe.wait_source(mode)
                return probe.source_mode()
            return read

        def tap(code, **kwargs):
            return lambda: raw.tap(stream, code, **kwargs)

        def chord(*parts):
            def go():
                for code, modifiers in parts:
                    raw.tap(stream, code, modifiers=modifiers)
                    time.sleep(0.15)
            return go

        t.phase("text and editing keys")
        probe.clear()
        step("a b", chord((keys.KEY_A, 0), (keys.KEY_B, 0)), "ab")
        step("select all, copy, right, paste", chord((keys.KEY_A, keys.COMMAND), (keys.KEY_C, keys.COMMAND), (keys.KEY_RIGHT, 0),
                                                     (keys.KEY_V, keys.COMMAND)), "abab")
        step("undo", chord((keys.KEY_Z, keys.COMMAND)), "ab")
        probe.clear()
        step("a b, left, b", chord((keys.KEY_A, 0), (keys.KEY_B, 0), (keys.KEY_LEFT, 0), (keys.KEY_B, 0)), "abb")
        t.check("the caret is after the typed b (the selection is empty)", probe.selection()[1] == 0, str(probe.selection()))

        t.phase("the input source")
        probe.set_source("abc")
        t.check("abc is selected", probe.source_mode() == "abc")
        step("kana key", tap(keys.KANA), "japanese", read=source_after("japanese"))
        step("eisu key", tap(keys.EISU), "abc", read=source_after("abc"))

        if args.wrong:
            t.phase("the check can fail")
            probe.clear()
            step("a", chord((keys.KEY_A, 0)), "b", must_differ=True)
        events = probe.events()
        (t.dir / "events.jsonl").write_text("".join(f"{e}\n" for e in events), encoding="utf-8")
        t.check("the probe recorded keys and text", any(e["kind"] == "key" for e in events) and any(e["kind"] == "text" for e in events),
                f"{len(events)} events")


if __name__ == "__main__":
    main()
