#!/usr/bin/env python3
"""Replays recorded key events into a server (G-89 Phase 3, docs/plan/key-record-replay-20261212.md §7): what a client sent for
each recorded key (`did.out` of a Windows or iPad recording, the `hardwareKey` calls' `out` of an Android one) goes through the protocol
(`RawClient`, no keyboard, no client app) into the Key Probe window of a server, at the recorded pace, and what the probe saw is
compared with what the probe saw on the device (the recording's `observed`: the presses, the repeats and the order with modifiers).

  python3 -I scripts/live/key_replay_server.py --server mac-vm                 # every recording made against a Mac server
  python3 -I scripts/live/key_replay_server.py --server mac-vm --client android --rows henkan,minus
  python3 -I scripts/live/key_replay_server.py --server mac-vm --wrong         # also one whose expectation is wrong on purpose

A recording is replayed only into a server of the platform it was recorded against (its context's `server`): the client sends
other events to the other platform. Before each recording the input source is set to the one its key matrix row starts from
(`probe.pre` in docs/ref/key-matrix.json, else ABC), the client's keyboard type is told as the device's client told it
(`setKeyboardType`), the text is cleared; after it no modifier may be held. The probe is started here and stopped on any exit.
Evidence: docs/tests/key-replay-server-<server>-<date>/ (RESULT.json, probe-events.jsonl)."""
import argparse
import json
import pathlib
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[0]))
import key_record  # noqa: E402

FIXTURES = key_record.FIXTURES
MATRIX = key_record.ROOT / "docs/ref/key-matrix.json"
PLATFORMS = {"mac": "macOS", "win": "windows"}
LONGEST_GAP = 1.0      # seconds: a pause longer than this between two recorded keys is shortened (the effect does not depend on it)
SHORTEST_GAP = 0.01


def sent_events(recording):
    """[(t, wire input event)] the client sent for the recording's keys, in order (`t` is the key's time in the recording)."""
    sent = []
    for event in recording["events"]:
        did = event.get("did") or {}
        if recording["client"] == "android":
            outs = [out for call in did.get("calls", []) if call.get("call") == "hardwareKey" for out in call.get("out", [])]
        else:
            outs = did.get("out", [])
        sent += [(event["t"], out) for out in outs]
    return sent


def keyboard_type(recording):
    """The keyboard type the device's client told the server for these keys (`setKeyboardType`), None when the recording does not say."""
    if recording["client"] == "android":
        types = [call["keyboardType"] for event in recording["events"] for call in (event.get("did") or {}).get("calls", [])
                 if call.get("call") == "hardwareKey" and call.get("keyboardType")]
        return types[0] if types else None
    if recording["client"] == "ipad":          # what the stage tells a Mac server: the layout the keys resolved to
        return recording["context"].get("keyboardType")
    is_jis = recording["context"].get("layoutIsJis")
    return None if is_jis is None else (42 if is_jis else 40)


def start_source(row):
    """The probe's input source a key matrix row starts from (`set_source` mode)."""
    pre = ((row or {}).get("probe") or {}).get("pre")
    return "japanese" if pre == "kana" else "abc"


def differences(expected, got):
    """What `got` (key_record.observed_from_probe of the replay) lacks or adds against the recording's `observed`."""
    lines = []
    for field in ("presses", "repeats"):
        if (expected.get(field) or {}) != (got.get(field) or {}):
            lines.append(f"{field}: the device's probe saw {expected.get(field) or {}}, the replay's {got.get(field) or {}}")
    # The order is compared only when the device's observer reported it (as dm_client_core::key_recording does).
    if expected.get("sequence") is not None and expected["sequence"] != got.get("sequence"):
        lines.append(f"order: the device's probe saw {expected.get('sequence')}, the replay's {got.get('sequence')}")
    return lines


def select(recordings, platform, clients=None, rows=None):
    """The (name, recording) pairs to replay into a server of `platform`: recorded against it by the client's own recorder (what it
    sent is in `did`; a recording made from a key logger has no `did`), with observed, of the clients and rows asked."""
    return [(name, recording) for name, recording in recordings
            if recording["context"].get("server") == platform and recording.get("observed")
            and all("did" in event for event in recording["events"])
            and (not clients or recording["client"] in clients) and (not rows or recording["row"] in rows)]


def load_recordings(folder=FIXTURES):
    return [(path.name, json.loads(path.read_text(encoding="utf-8"))) for path in sorted(pathlib.Path(folder).glob("*/*.json"))]


def replay(raw, stream, sent, sleep=time.sleep):
    previous = None
    for t, event in sent:
        if previous is not None:
            sleep(min(max(t - previous, SHORTEST_GAP), LONGEST_GAP))
        raw.send("input", {"streamID": stream, "event": event})
        previous = t


def main():
    from testlib import Ledger, Run  # noqa: PLC0415  (the offline tests import this file without a lab)
    from testlib.keyprobe import SERVERS  # noqa: PLC0415
    from testlib.lab import device_name  # noqa: PLC0415

    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", required=True, type=device_name, choices=sorted(SERVERS))
    ap.add_argument("--client", action="append", choices=key_record.CLIENTS, help="only this client's recordings (repeatable)")
    ap.add_argument("--rows", help="only these rows (comma-separated)")
    ap.add_argument("--wrong", action="store_true", help="also replay one recording against another's observed: it must differ")
    args = ap.parse_args()
    kind, ssh_host, raw_host = SERVERS[args.server]
    if not (raw_host and ssh_host):
        ap.error("configure the server's address and SSH host in Config/LiveTest.local.json")
    platform = PLATFORMS[kind]
    chosen = select(load_recordings(), platform, set(args.client or ()), set(args.rows.split(",")) if args.rows else None)
    matrix_rows = key_record.matrix_rows(json.loads(MATRIX.read_text(encoding="utf-8"))) if MATRIX.exists() else {}

    with Run(f"key-replay-server-{args.server}") as t, Ledger(log=t.log) as owned:
        replay_all(t, owned, args, raw_host, platform, chosen, matrix_rows)
    sys.exit(1 if t.failed or owned.errors else 0)


def replay_all(t, owned, args, raw_host, platform, chosen, matrix_rows):
    from testlib import RawClient  # noqa: PLC0415
    from testlib.keyprobe import probe_for  # noqa: PLC0415

    t.check(f"there are recordings made against a {platform} server", bool(chosen), f"{len(chosen)}")
    if not chosen:
        return
    t.phase("the probe")
    probe = probe_for(args.server, time.strftime("%H%M%S"), ledger=owned, log=t.log)
    ready = probe.start()

    def keep_events():         # kept when a step fails too: the probe's events are the evidence
        events = probe.events()
        (t.dir / "probe-events.jsonl").write_text("".join(json.dumps(e, ensure_ascii=False) + "\n" for e in events), encoding="utf-8")
    owned.add("probe-events.jsonl", keep_events)
    t.check("the probe is up and fit for a check", True, f"{ready.get('platform')} window {ready.get('windowNumber')}")
    raw = RawClient(raw_host, name="key-replay-server")
    owned.add("protocol connection", raw.close)
    opened = raw.open_window(probe.title, timeout=30)
    t.check("the server lists the probe window and a stream opens", opened is not None, probe.title)
    if opened is None:
        return
    stream, _window = opened
    t.check("the probe's window is the focused one", probe.status().get("focused") is True)
    told = None

    def run_one(name, recording, expected):
        nonlocal told
        kind_told = keyboard_type(recording)
        if kind_told is not None and kind_told != told:
            raw.send("setKeyboardType", {"keyboardType": kind_told})
            told = kind_told
        probe.set_source(start_source(matrix_rows.get(recording["row"])))
        probe.clear()
        probe.settle()
        since = probe.last_seq()
        replay(raw, stream, sent_events(recording))
        probe.settle(timeout=5)
        keys = [event for event in probe.events(since) if event.get("kind") == "key"]
        got = key_record.observed_from_probe(keys, "replay")
        held = probe.mods_held()
        return differences(expected, got), held

    for name, recording in chosen:
        t.phase(f"{name}")
        found, held = run_one(name, recording, recording["observed"])
        t.check(f"{name}: the probe saw what it saw on the device", not found, "; ".join(found) or "same")
        t.check(f"{name}: no modifier is held after it", held == [], f"held {held}")
    other = next((pair for pair in chosen[1:] if differences(pair[1]["observed"], chosen[0][1]["observed"])), None)
    if args.wrong and other is not None:
        t.phase("the check can fail")
        (name, recording), (other_name, wrong) = chosen[0], other
        found, _ = run_one(name, recording, wrong["observed"])
        t.check(f"{name} against {other_name}'s observed: a difference is found (the check can fail)", bool(found), "; ".join(found))
    probe.set_source("abc")


if __name__ == "__main__":
    main()
