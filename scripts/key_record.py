#!/usr/bin/env python3
"""Key recordings for replay tests (G-89, docs/plan/key-record-replay-20261212.md).

A recording is the raw key events a client received on a device, with what came of them, replayed by the client's own
unit tests (`dm_client_core::key_recording`; the iPad's: `IPadKeyRecording` in DMInput). They live in Packages/DeskMeltKit/Tests/Fixtures/input/key-recordings/<client>/.

  python3 -I scripts/key_record.py from-keys-log LOG --from-ms A --to-ms B --row ID --machine M --os OS --keyboard K \\
      --recorded-at DATE --context JSON [--observed JSON] [--known-defect TEXT] [--note TEXT] [--source-label TEXT] --out FILE
        a Windows recording from the low-level hook lines ("LL") of the key logger (scripts/live/hid_rawinput_hook.ps1),
        which sees what the client's hook sees; the lines between the two logger times (ms, inclusive)
  python3 -I scripts/key_record.py from-matrix-run RUN_DIR --label L --machine M --os OS --keyboard K --recorded-at DATE \\
      [--context JSON] --observer TEXT --source-label TEXT [--matrix docs/ref/key-matrix.json] [--out-dir DIR]
        one recording per row of a key matrix run (hid_keys_check.py --matrix): the Comet's steps
        (hid-events.jsonl) split the run into rows, the client's own recorder (client-keys.jsonl, from --record: the
        events, what the client did with each and its settings) or else the key logger's events (keys.log, with the
        settings given as --context) and the Key Probe's key downs (probe-events.jsonl) of each row's time become its
        events and what the server saw; the client's recording says which client it is (Windows, Android, whose
        recorder writes the KeyEvent's fields, or the iPad, whose recorder writes the press's phase); the key logger is
        Windows only
  python3 -I scripts/key_record.py check FILE...      validate recordings
  python3 -I scripts/key_record.py diff OLD NEW       compare two recordings' events (a new OS or keyboard gives others)

Only the key events of the test's own steps belong in a recording: never anyone's typing. A recording is tracked by Git
(and published with the repository): use generic machine names (windows-pc, mac-server), never a host name.
"""
import argparse
import json
import pathlib
import re
import sys

FORMAT = 1
CLIENTS = ("windows", "android", "ipad")
ROOT = pathlib.Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "Packages/DeskMeltKit/Tests/Fixtures/input/key-recordings"

LL_LINE = re.compile(r"^\s*(\d+)\s+LL\s+(\S+)\s+vk=0x([0-9A-Fa-f]+) scan=0x([0-9A-Fa-f]+) hkl=([0-9A-Fa-f]+) flags=0x([0-9A-Fa-f]+)")
MESSAGES = {"DOWN": "keyDown", "UP": "keyUp", "SDWN": "sysKeyDown", "SUP": "sysKeyUp"}
INJECTED = 0x10


def parse_keys_log(text):
    """The low-level hook lines of a key logger log: [(ms, {vk, scan, flags, message}, hkl)]."""
    events = []
    for line in text.splitlines():
        match = LL_LINE.match(line)
        if not match:
            continue
        ms, message, vk, scan, hkl, flags = match.groups()
        if message not in MESSAGES:
            raise ValueError(f"unknown message {message!r} in {line.strip()!r}")
        events.append((int(ms), {"vk": int(vk, 16), "scan": int(scan, 16), "flags": int(flags, 16), "message": MESSAGES[message]}, hkl.upper()))
    return events


def windows_recording(text, *, from_ms, to_ms, row, machine, os_name, keyboard, recorded_at, context, source,
                      observed=None, known_defect=None, note=None, keep_injected=False):
    picked = [(ms, key, hkl) for ms, key, hkl in parse_keys_log(text) if from_ms <= ms <= to_ms]
    if not keep_injected:
        picked = [(ms, key, hkl) for ms, key, hkl in picked if not key["flags"] & INJECTED]
    if not picked:
        raise ValueError(f"no low-level hook event between {from_ms} and {to_ms} ms")
    layouts = sorted({hkl for _, _, hkl in picked})
    first = picked[0][0]
    recording = {
        "format": FORMAT, "client": "windows", "row": row, "machine": machine, "os": os_name, "keyboard": keyboard,
        "recordedAt": recorded_at, "source": source,
    }
    if known_defect:
        recording["knownDefect"] = known_defect
    if note:
        recording["note"] = note
    recording["context"] = dict(context, osKeyboardLayouts=layouts)
    recording["events"] = [{"t": round((ms - first) / 1000, 3), "in": key} for ms, key, _ in picked]
    if observed:
        recording["observed"] = observed
    return recording


def recorder_client(entries):
    """Which client wrote the recorder lines: Android's events carry the KeyEvent's `keyCode`, the iPad's the press's `phase`,
    Windows' the hook's `vk`."""
    event = next((entry for entry in entries if entry["kind"] == "event"), None)
    if event is not None and "keyCode" in event["in"]:
        return "android"
    if event is not None and "phase" in event["in"]:
        return "ipad"
    return "windows"


def client_recording(entries, *, from_ms, to_ms, row, machine, os_name, keyboard, recorded_at, source, observed=None, note=None):
    """A recording from the client's own recorder lines between two of its times (ms, inclusive): the events with what the
    client did with each (`did`) and the settings it had at the first one."""
    context, events = client_record_row(entries, from_ms=from_ms, to_ms=to_ms)
    first = events[0]["time"]
    recording = {
        "format": FORMAT, "client": recorder_client(entries), "row": row, "machine": machine, "os": os_name, "keyboard": keyboard,
        "recordedAt": recorded_at, "source": source,
    }
    if note:
        recording["note"] = note
    recording["context"] = context
    recording["events"] = [{"t": round((event["time"] - first) / 1000, 3), "in": event["in"], "did": event["did"]} for event in events]
    if observed:
        recording["observed"] = observed
    return recording


# -- a key matrix run (scripts/live/hid_keys_check.py --matrix): hid-events.jsonl (what the Comet sent, the Mac's clock),
#    keys.log (the key logger on the Windows client, its own clock) and probe-events.jsonl (the Key Probe on the server, its clock)

CLUSTER_GAP_MS = 900          # the Comet's keys of one step follow each other closer than this; steps are further apart
MODIFIER_KEYS = {"ShiftLeft", "ShiftRight", "ControlLeft", "ControlRight", "AltLeft", "AltRight", "MetaLeft", "MetaRight"}
PROBE_MODIFIERS = ("shift", "ctrl", "alt", "meta")   # the Key Probe adds fn to arrows and function keys itself: not compared
ROW_KINDS = {"ime", "tap_twice", "modifier", "chars", "nav", "fkeys"}   # rows whose steps are only the row's own keys
ALIGN_TOLERANCE_MS = 250
# What a Mac server turns DeskMelt's JIS wire codes into before an app sees them (InputMethodKeyResolver.swift, docs/ref/ime-keys.md):
# 変換 (0x100) and ひらがな (0x103) -> かな (0x68), 無変換 (0x101) -> 英数 (0x66); 半角/全角 (0x102) -> 英数 when Japanese input is on,
# かな when it is off, so it follows the input source the row starts from (its probe's "pre").
MAC_SERVER_WIRE = {"256": 0x68, "257": 0x66, "259": 0x68}
INPUT_METHOD_TOGGLE = "258"
BEFORE_MS = 300
KEY_MADE_CHANGES = {"layoutIsJis", "evidence", "keyboardType"}   # what a row's own keys change in the client's context (client_record_row)
AFTER_MS = 800


def parse_client_record(text):
    """The client's recorder lines (key-record.jsonl, `WindowsRecorderLine` / `AndroidRecorderLine`) in their order:
    [{kind, time, ...}]."""
    entries = []
    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        entry = json.loads(line)
        if entry.get("kind") not in ("context", "event"):
            raise ValueError(f"line {number} of the client's recording: unknown kind {entry.get('kind')!r}")
        entries.append(entry)
    return entries


def client_record_row(entries, *, from_ms, to_ms):
    """The context and the events of one row (`time` from_ms..to_ms inclusive) of the client's recording: (context, [event]).
    The context is the last one before the row's first event. A context line inside the row may only change what the keys
    themselves change, which the replay does too: the layout (Windows: the router's `layoutIsJis` after a key only a Japanese
    keyboard has) or what the keyboards had shown (Android and the iPad: `evidence`, and on the iPad the `keyboardType` it gives);
    one that repeats the last means the window came to the
    front again (a new router), and another change (the local input method, a composition, a setting) is not replayed: both are
    refused."""
    first = next((index for index, entry in enumerate(entries) if entry["kind"] == "event" and from_ms <= entry["time"] <= to_ms), None)
    if first is None:
        raise ValueError(f"no event of the client's recording between {from_ms} and {to_ms} ms")
    context = next((entry["context"] for entry in reversed(entries[:first]) if entry["kind"] == "context"), None)
    if context is None:
        raise ValueError(f"no context before the event at {entries[first]['time']} ms")
    events, current = [], context
    for entry in entries[first:]:
        if entry["time"] > to_ms:
            break
        if entry["kind"] == "event":
            events.append(entry)
            continue
        changed = {key for key in set(current) | set(entry["context"]) if current.get(key) != entry["context"].get(key)}
        if not changed:
            raise ValueError(f"the window came to the front again at {entry['time']} ms, inside the row")
        if not changed <= KEY_MADE_CHANGES:
            raise ValueError(f"the client's settings changed inside the row at {entry['time']} ms: {sorted(changed)}")
        current = entry["context"]
    return context, events


def comet_clusters(hid_events):
    """The Comet's key events in steps: [{start, end, keys}] in ms of the Mac's clock."""
    clusters = []
    for event in hid_events:
        ms = event["t_ns"] / 1e6
        if not clusters or ms - clusters[-1]["end"] > CLUSTER_GAP_MS:
            clusters.append({"start": ms, "end": ms, "keys": set()})
        clusters[-1]["end"] = ms
        clusters[-1]["keys"].add(event["key"])
    return clusters


def matrix_rows(matrix):
    return {row["id"]: row for group in matrix["groups"] for row in group["rows"]}


def row_comet_keys(row):
    if row["probe"]["kind"] == "fkeys":
        return set(row["probe"]["keys"])
    return {re.match(r"[A-Za-z0-9]+", row["comet"]).group(0)}


def row_spans(phases, rows, clusters):
    """[(row id, first cluster index, last cluster index)] for the rows of the run that a recording can hold: from the first step with
    the row's key after the previous row, while the steps have it (a row's set-up typing, e.g. the text before an arrow, is left out)."""
    spans, cursor = [], 0
    for phase in phases:
        row_id = phase.split(":")[0]
        row = rows.get(row_id)
        if not row or not row.get("probe") or row["probe"]["kind"] not in ROW_KINDS:
            continue
        keys = row_comet_keys(row)
        first = next((index for index in range(cursor, len(clusters)) if clusters[index]["keys"] & keys), None)
        if first is None:
            raise ValueError(f"no step of the Comet with {sorted(keys)} for {row_id} after step {cursor}")
        last = first
        while last + 1 < len(clusters) and clusters[last + 1]["keys"] & keys:
            last += 1
        spans.append((row_id, first, last))
        cursor = last + 1
    return spans


def logger_offset(hid_events, logged, check=None):
    """Logger ms minus the Mac's ms: the first key the Comet sent (of `check`, default all) is the first logged event, or the
    next one if the first does not fit; every key down of `check` must then have a logged event close to it. The client's own
    recording has only the keys of the window in front, so it is checked with the keys of the rows taken."""
    check = check if check is not None else hid_events
    anchor = check[0]["t_ns"] / 1e6
    times = [ms for ms, _, _ in logged]
    downs = [event for event in check if event["state"] == "down"]
    first_missing = None
    for candidate in times[:200]:
        offset = candidate - anchor
        missing = [event["key"] for event in downs
                   if not any(abs(ms - (event["t_ns"] / 1e6 + offset)) <= ALIGN_TOLERANCE_MS for ms in times)]
        if not missing:
            return offset
        first_missing = first_missing or missing
    raise ValueError(f"the key logger's clock does not line up with the Comet's: no logged event near {(first_missing or [])[:5]}")


def probe_offset(hid_events, probe_keys):
    """Probe ms minus the Mac's ms (with the trip to the server in it), from the first key the Comet sent that is not a modifier
    and the first key down the probe saw."""
    first = next(event for event in hid_events if event["state"] == "down" and event["key"] not in MODIFIER_KEYS)
    first_down = next(event for event in probe_keys if event["phase"] == "down")
    return first_down["t_ms"] - first["t_ns"] / 1e6


def probe_key(event):
    """The key of a Key Probe's key event: a Mac probe's `keyCode`, a Windows probe's `vk` (a Windows server types most keys by
    scan code, so the virtual key comes from its layout; such a recording's observed is compared with the server itself, by
    scripts/live/key_replay_server.py, not by the client's unit tests)."""
    return event["keyCode"] if "keyCode" in event else event["vk"]


def observed_from_probe(probe_keys, by):
    presses, repeats, sequence = {}, {}, []
    for event in probe_keys:
        if event["phase"] != "down":
            continue
        key = probe_key(event)
        target = repeats if event.get("repeat") else presses
        target[str(key)] = target.get(str(key), 0) + 1
        if not event.get("repeat"):
            sequence.append({"keyCode": key, "mods": [name for name in PROBE_MODIFIERS if name in event.get("mods", [])]})
    observed = {"by": by, "presses": presses, "sequence": sequence}
    if repeats:
        observed["repeats"] = repeats
    return observed


def mac_server_translates(row):
    translates = dict(MAC_SERVER_WIRE)
    pre = row["probe"].get("pre")
    if pre in ("eisu", "kana"):
        translates[INPUT_METHOD_TOGGLE] = 0x68 if pre == "eisu" else 0x66
    return translates


def matrix_cells(result):
    """{row id: (cell, detail)} from a run's RESULT.json."""
    cells = {}
    for check in result.get("checks", []):
        match = re.match(r"(\w+): (\S{3})$", check["name"])
        if match:
            cells[match.group(1)] = (match.group(2), check.get("detail", ""))
    return cells


def matrix_run_recordings(run_dir, matrix, *, label, machine, os_name, keyboard, recorded_at, context, observer, source_label,
                          skip=()):
    """One recording per row of a key matrix run (the rows ROW_KINDS takes), but the rows in `skip`. With the client's own
    recording (client-keys.jsonl) its events, what it did and its settings are taken (`context` must then be None); without
    one, the key logger's events (keys.log) and `context`."""
    run_dir = pathlib.Path(run_dir)
    hid_events = [json.loads(line) for line in (run_dir / "hid-events.jsonl").read_text(encoding="utf-8").splitlines() if line.strip()]
    record_path = run_dir / "client-keys.jsonl"
    entries = parse_client_record(record_path.read_text(encoding="utf-8")) if record_path.exists() else None
    if entries is not None and context is not None:
        raise ValueError("the client's recording has its own settings: give no --context")
    if entries is None and context is None:
        raise ValueError("no client-keys.jsonl in the run: give the client's settings as --context")
    if entries is not None:
        log_text = None
        logged = [(entry["time"], entry["in"], None) for entry in entries if entry["kind"] == "event"]
    else:
        log_text = (run_dir / "keys.log").read_text(encoding="utf-8-sig")
        logged = [entry for entry in parse_keys_log(log_text) if not entry[1]["flags"] & INJECTED]
    probe_keys = [event for event in map(json.loads, filter(str.strip, (run_dir / "probe-events.jsonl").read_text(encoding="utf-8").splitlines()))
                  if event.get("kind") == "key"]
    result = json.loads((run_dir / "RESULT.json").read_text(encoding="utf-8"))
    clusters = comet_clusters(hid_events)
    cells = matrix_cells(result)
    rows = matrix_rows(matrix)
    spans = [span for span in row_spans(result["phases"], rows, clusters) if span[0] not in skip]
    if not spans:
        return []
    taken = None
    if entries is not None:
        times = [(clusters[first]["start"], clusters[last]["end"]) for _, first, last in spans]
        taken = [event for event in hid_events if any(start <= event["t_ns"] / 1e6 <= end for start, end in times)]
    to_logger, to_probe = logger_offset(hid_events, logged, taken), probe_offset(hid_events, probe_keys)
    recordings = []
    for row_id, first, last in spans:
        # the row's time, kept clear of the steps before and after it
        start = max(clusters[first]["start"] - BEFORE_MS, clusters[first - 1]["end"] + 50 if first else float("-inf"))
        end = min(clusters[last]["end"] + AFTER_MS, clusters[last + 1]["start"] - 50 if last + 1 < len(clusters) else float("inf"))
        keys = [event for event in probe_keys if start <= event["t_ms"] - to_probe <= end]
        cell, detail = cells.get(row_id, ("？？？", ""))
        observed = observed_from_probe(keys, observer)
        from_ms, to_ms = round(start + to_logger), round(end + to_logger)
        row_context = client_record_row(entries, from_ms=from_ms, to_ms=to_ms)[0] if entries is not None else context
        if row_context.get("server") == "macOS":
            observed["serverTranslates"] = mac_server_translates(rows[row_id])
        note = f"key matrix cell {cell} (OS / client / server): {detail}" if detail else f"key matrix cell {cell}"
        if entries is not None:
            recording = client_recording(
                entries, from_ms=from_ms, to_ms=to_ms, row=row_id, machine=machine, os_name=os_name, keyboard=keyboard,
                recorded_at=recorded_at,
                source=f"key matrix run {source_label}: the client's key recorder (G-89), lined up with hid-events.jsonl and "
                       f"probe-events.jsonl", observed=observed, note=note)
        else:
            recording = windows_recording(
                log_text, from_ms=from_ms, to_ms=to_ms, row=row_id, machine=machine, os_name=os_name,
                keyboard=keyboard, recorded_at=recorded_at, context=context,
                source=f"key matrix run {source_label}: keys.log (key logger, low-level hook), lined up with hid-events.jsonl and "
                       f"probe-events.jsonl", observed=observed, note=note)
        recordings.append((f"{machine}-{label}-{row_id}.json", recording))
    return recordings


def dump(recording):
    """The recording as text: the header indented, one event per line (a recording has hundreds of events)."""
    head = {key: value for key, value in recording.items() if key != "events"}
    text = json.dumps(head, ensure_ascii=False, indent=1)
    events = ",\n".join("  " + json.dumps(event, ensure_ascii=False) for event in recording["events"])
    return text[:-2] + ',\n "events": [\n' + events + "\n ]\n}\n"


def validate(recording):
    """Problems of one recording (empty when it is fine)."""
    problems = []
    for field in ("format", "client", "row", "machine", "os", "keyboard", "recordedAt", "source", "context", "events"):
        if field not in recording:
            problems.append(f"no {field}")
    if problems:
        return problems
    if recording["format"] != FORMAT:
        problems.append(f"format {recording['format']} is not {FORMAT}")
    if recording["client"] not in CLIENTS:
        problems.append(f"unknown client {recording['client']!r}")
    events = recording["events"]
    if not events:
        problems.append("no events")
    times = [event.get("t") for event in events]
    if any(not isinstance(t, (int, float)) for t in times):
        problems.append("an event has no time")
    elif times != sorted(times):
        problems.append("the events are not in time order")
    if any("in" not in event for event in events):
        problems.append("an event has no 'in'")
    if "observed" not in recording and not any("did" in event for event in events):
        problems.append("nothing to compare a replay with (no 'observed', no 'did')")
    # A Windows server's observed is compared only on that server, with what the client sent (`did`): an event without it
    # would be compared with nothing (dm_client_core::key_recording::comparable_against).
    if (recording["context"] or {}).get("server") == "windows" and not all("did" in event for event in events):
        problems.append("a recording against a Windows server needs 'did' on every event")
    return problems


def diff(old, new):
    """The differences between two recordings' events (inputs and their order; times only when one is 50 ms off or more)."""
    lines = []
    if len(old["events"]) != len(new["events"]):
        lines.append(f"{len(old['events'])} events -> {len(new['events'])}")
    for index, (a, b) in enumerate(zip(old["events"], new["events"])):
        if a["in"] != b["in"]:
            lines.append(f"event {index}: {a['in']} -> {b['in']}")
        elif abs(a["t"] - b["t"]) >= 0.05:
            lines.append(f"event {index}: t {a['t']} -> {b['t']}")
    return lines


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    log = commands.add_parser("from-keys-log")
    log.add_argument("log")
    log.add_argument("--from-ms", type=int, required=True)
    log.add_argument("--to-ms", type=int, required=True)
    for name in ("row", "machine", "os", "keyboard", "recorded-at", "context", "out"):
        log.add_argument(f"--{name}", required=True)
    log.add_argument("--observed")
    log.add_argument("--known-defect")
    log.add_argument("--note")
    log.add_argument("--keep-injected", action="store_true")
    log.add_argument("--source-label", help="what to call the log in the recording (default: its file name); a recording is "
                                            "tracked by Git, so no host name or local path")
    run = commands.add_parser("from-matrix-run")
    run.add_argument("run_dir")
    run.add_argument("--matrix", default=str(ROOT / "docs/ref/key-matrix.json"))
    for name in ("label", "machine", "os", "keyboard", "recorded-at", "observer", "source-label"):
        run.add_argument(f"--{name}", required=True)
    run.add_argument("--context", help="the client's settings (JSON) for a run without the client's own recording (client-keys.jsonl)")
    run.add_argument("--out-dir", help="default: the fixtures' folder of the client (key-recordings/<client>)")
    run.add_argument("--skip", action="append", default=[], metavar="ROW=REASON",
                     help="leave a row out (a run where the row's keys did not reach the server for another reason); repeatable")
    check = commands.add_parser("check")
    check.add_argument("files", nargs="+")
    compare = commands.add_parser("diff")
    compare.add_argument("old")
    compare.add_argument("new")
    args = parser.parse_args(argv)

    if args.command == "from-keys-log":
        path = pathlib.Path(args.log)
        recording = windows_recording(
            path.read_text(encoding="utf-8-sig"), from_ms=args.from_ms, to_ms=args.to_ms, row=args.row, machine=args.machine,
            os_name=args.os, keyboard=args.keyboard, recorded_at=args.recorded_at, context=json.loads(args.context),
            source=f"key logger (scripts/live/hid_rawinput_hook.ps1, low-level hook) {args.source_label or path.name} "
                   f"{args.from_ms}-{args.to_ms} ms",
            observed=json.loads(args.observed) if args.observed else None, known_defect=args.known_defect, note=args.note,
            keep_injected=args.keep_injected)
        problems = validate(recording)
        if problems:
            print("\n".join(problems), file=sys.stderr)
            return 1
        out = pathlib.Path(args.out)
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(dump(recording), encoding="utf-8")
        print(f"{out}: {len(recording['events'])} events")
        return 0
    if args.command == "from-matrix-run":
        recordings = matrix_run_recordings(
            args.run_dir, json.loads(pathlib.Path(args.matrix).read_text(encoding="utf-8")), label=args.label, machine=args.machine,
            os_name=args.os, keyboard=args.keyboard, recorded_at=args.recorded_at,
            context=json.loads(args.context) if args.context else None, observer=args.observer, source_label=args.source_label, skip={item.split("=")[0] for item in args.skip})
        for item in args.skip:
            print(f"left out: {item}")
        bad = [(name, problem) for name, recording in recordings for problem in validate(recording)]
        for name, problem in bad:
            print(f"{name}: {problem}", file=sys.stderr)
        if bad:
            return 1
        out_dir = pathlib.Path(args.out_dir) if args.out_dir else FIXTURES / (recordings[0][1]["client"] if recordings else "windows")
        out_dir.mkdir(parents=True, exist_ok=True)
        for name, recording in recordings:
            (out_dir / name).write_text(dump(recording), encoding="utf-8")
            print(f"{name}: {len(recording['events'])} events, {sum(recording['observed']['presses'].values())} presses seen")
        return 0
    if args.command == "check":
        failed = 0
        for name in args.files:
            problems = validate(json.loads(pathlib.Path(name).read_text(encoding="utf-8")))
            for problem in problems:
                print(f"{name}: {problem}")
            failed += bool(problems)
        print(f"{len(args.files) - failed}/{len(args.files)} recordings are fine")
        return 1 if failed else 0
    lines = diff(*(json.loads(pathlib.Path(name).read_text(encoding="utf-8")) for name in (args.old, args.new)))
    print("\n".join(lines) if lines else "the same events")
    return 1 if lines else 0


if __name__ == "__main__":
    sys.exit(main())
