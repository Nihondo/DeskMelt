#!/usr/bin/env python3
"""Real-keyboard check (G-67): keys from the Comet Q (a USB HID keyboard) through a DeskMelt client to a mac-vm document.

  python3 -I scripts/live/hid_keys_check.py --target android-tablet            # Android (adb over Wi-Fi: DESKMELT_ANDROID_SERIAL); --target android-handheld likewise
  python3 -I scripts/live/hid_keys_check.py --target windows-pc          # Windows client
  python3 -I scripts/live/hid_keys_check.py --target ipad --confirm-target ipad
  python3 -I scripts/live/hid_keys_check.py --target local-mac          # the Mac client on this Mac (every key-down checks it is in front)

The Comet must be plugged into the target (one machine at a time, see docs/ref/test-environment.md 3.5); the script
refuses before sending a key when it is not (`CometKeyboard.expect_target`). The script makes its own TextEdit document on
mac-vm, waits until the client has opened that window (the server's log shows its stream; a person opens it on the target:
that is the one manual step), and then checks, reading the document and mac-vm's input source back:
  1. plain characters (the client's key remapping is empty), 2. copy / paste / line start / undo with ⌘ (Ctrl on the Windows
  client), 3. 変換 / 無変換 / ひらがな (and 半角/全角 on iPad and Windows) change mac-vm's input source (TIS, every 50 ms);
  on Windows a second 半角/全角 within 700 ms is dropped.
Android: the local input method must be off (Settings › Keyboard) and, on HyperOS, `is_custom_shortcut_effective` 0.
Closes only the document it made. Evidence: docs/tests/hid-keys-<target>-<date>/ (RESULT.json, hid-events.jsonl, tis.log).

A person's step takes minutes, so it can be done in two runs: `--prepare` makes the document and leaves it open (prints its
id); open it on the target, then run `--target T --window-id ID [--close]` (the run waits for the stream, checks, and only
with `--close` closes the document at the end).
"""
import argparse
import json
import os
import pathlib
import re
import subprocess
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[0]))
from testlib import CometKeyboard, Ledger, McpClient, Run, ps, wait_until  # noqa: E402
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE.parents[0]))
import close_textedit_doc  # noqa: E402
import key_matrix  # noqa: E402
from testlib.hidkbd import ANDROID_TARGETS, WINDOWS_TARGETS, android_serial  # noqa: E402
from testlib.keyprobe import SERVERS, probe_for  # noqa: E402
from testlib.lab import device_name, device_role, device_value  # noqa: E402

ADB = os.environ.get("ADB", "/opt/homebrew/share/android-commandlinetools/platform-tools/adb")
TIS_SWIFT = HERE / "hid_tis_watch.swift"
SHORT = {"hold_ms": 60, "gap_ms": 30}   # a short press: a long one makes the target repeat the key
EMPTY_REMAP = {"macServer": [], "windowsServer": []}


def tis_states(log):
    """`hid_tis_watch` output -> the input sources in order, consecutive duplicates removed ("ABC" / "Japanese")."""
    states = []
    for line in log.splitlines():
        parts = line.split()
        if len(parts) != 2 or parts[1] == "end":
            continue
        name = "Japanese" if "Kotoeri" in parts[1] or parts[1].endswith(".Japanese") else parts[1].rsplit(".", 1)[-1]
        if not states or states[-1] != name:
            states.append(name)
    return states


def guard_front_app(kb):
    """The Mac client runs on this Mac: a key typed while another app is in front would go into it (an editor, a terminal).
    Every key-down asks `lsappinfo` for the front app first and stops the run when it is not the DeskMelt client."""
    from testlib.hidkbd import TargetMismatch, front_bundle_id, is_deskmelt_client
    send = kb._send

    def guarded(key, is_down):
        if is_down:
            front = subprocess.run(["lsappinfo", "front"], capture_output=True, text=True, timeout=5)
            info = subprocess.run(["lsappinfo", "info", "-only", "bundleid", front.stdout.strip()],
                                  capture_output=True, text=True, timeout=5)
            if front.returncode != 0 or info.returncode != 0 or not is_deskmelt_client(front_bundle_id(info.stdout)):
                raise TargetMismatch(f"the DeskMelt client is no longer in front ({info.stdout.strip()}): stopped before {key}")
        send(key, is_down)
    kb._send = guarded


def ime_plan(target):
    """(keys to send, one of them may be ("double", key, seconds)), expected input sources after the initial one."""
    base = ["henkan", "muhenkan", "henkan", "muhenkan"]
    expected = ["Japanese", "ABC", "Japanese", "ABC"]
    if target in ("ipad", "windows-pc"):      # 半角/全角 toggles on the server (the iPad needs 変換/無変換 first, to see a JIS keyboard)
        base += ["hankaku", "hankaku"]
        expected += ["Japanese", "ABC"]
    if target == "windows-pc":               # a second press within 700 ms is dropped: one change, not two
        base += [("double", "hankaku", 0.3), "muhenkan"]
        expected += ["Japanese", "ABC"]
    return base, expected


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--target", required=True, type=device_role, choices=["ipad", *ANDROID_TARGETS, "windows-pc", "local-mac"])
    ap.add_argument("--confirm-target", dest="confirm", type=device_role)
    ap.add_argument("--server", default=device_name("mac-vm"), type=device_name, choices=sorted(SERVERS),
                    help="the server whose window is typed into (the MCP server's name or configured role)")
    ap.add_argument("--ssh", default=None, help="the server's ssh host (default: by --server)")
    ap.add_argument("--editor", choices=["keyprobe", "textedit"], default="keyprobe",
                    help="the typing target on the server: the Key Probe (docs/ref/keyprobe.md; Mac and Windows servers) or TextEdit (Mac servers, "
                         "the older way, for comparison)")
    ap.add_argument("--probe-id", help="with --editor keyprobe on a Mac server: take over the probe that --prepare started (its id)")
    ap.add_argument("--ready-timeout", type=int, default=180, help="seconds to wait for the window to be opened on the target")
    ap.add_argument("--skip-ime", action="store_true")
    ap.add_argument("--prepare", action="store_true", help="only make the typing target (left open) and print its id (TextEdit: the document's window id; "
                    "key probe: the probe id, Mac servers only)")
    ap.add_argument("--window-id", type=int, help="check this existing document (made by --prepare) instead of making one")
    ap.add_argument("--matrix", action="store_true", help="instead of the fixed checks: run every row of docs/ref/key-matrix.json that has a probe")
    ap.add_argument("--record", action="store_true",
                    help="with --matrix on a Windows, Android or iPad client: the client records its own key events for the replay tests "
                         "(G-89; Android: a debuggable build; iPad: a Debug build, its devicectl id as \"devicectl\" of the ipad role in "
                         "Config/LiveTest.local.json); "
                         "they are kept as client-keys.jsonl (scripts/key_record.py from-matrix-run makes recordings of them)")
    ap.add_argument("--rows", help="with --matrix: only these group ids (A, C …) and / or row ids (henkan …), comma separated")
    ap.add_argument("--expect-layout", choices=["jis", "ansi"], default="jis",
                    help="with --matrix: the symbol keys' expectation: the characters printed on a JIS keyboard (default), or the US ones, "
                         "for a client whose OS takes the Comet for an ANSI keyboard (iPadOS or Android set to ANSI / English (US)). "
                         "An ansi run is not merged into the table (it is measured against another expectation).")
    ap.add_argument("--close", action="store_true", help="with --window-id: close the document at the end (without saving)")
    args = ap.parse_args()
    if args.record and not (args.matrix and (args.target in WINDOWS_TARGETS or args.target in ANDROID_TARGETS or args.target == "ipad")):
        ap.error("--record is for --matrix on a Windows, Android or iPad client")
    if args.record and args.target == "ipad" and not device_value("ipad", "devicectl"):
        ap.error("--record on the iPad needs its devicectl id: \"devicectl\" of the ipad role in Config/LiveTest.local.json")
    if args.record and args.target in WINDOWS_TARGETS and not device_value(args.target, "ssh"):
        ap.error(f"--record on {args.target} needs its SSH host: \"ssh\" of the {args.target} role in Config/LiveTest.local.json")
    cmd = "ctrl" if args.target in WINDOWS_TARGETS else "cmd"   # the Windows client turns Ctrl into ⌘
    srv = args.server
    args.ssh = args.ssh or SERVERS[srv][1]
    if not args.ssh and not (args.prepare and args.editor == "textedit"):
        ap.error("supply --ssh or configure the server's SSH host in Config/LiveTest.local.json")
    if args.editor == "textedit" and SERVERS[srv][0] != "mac":
        raise SystemExit("--editor textedit is for Mac servers; use --editor keyprobe")

    def ssh(command, stdin=None):
        return subprocess.run(["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10", args.ssh, command], input=stdin,
                              capture_output=True, text=True, timeout=90).stdout

    def make_doc(mcp):
        def windows():
            return mcp.call("windows", server=srv, app="TextEdit").require_ok().data["windows"]
        existing = windows()
        launched = []
        if not existing:
            # No window to receive ⌘N (the earlier ones were closed): start TextEdit; what it opens by itself (the Open panel, or an
            # empty document) is put away again below.
            mcp.call("launch_app", server=srv, app="com.apple.TextEdit", wait_window=True).require_ok()
            launched = existing = wait_until(windows, 15, what="a TextEdit window after launching it")
        ids_before = {w["windowID"] for w in existing}
        mcp.call("key", server=srv, window_id=existing[0]["windowID"], chord="cmd+n").require_ok()
        doc = wait_until(lambda: [w for w in windows() if w["windowID"] not in ids_before and w["title"] not in ("保存", "開く")],
                         10, what="new TextEdit document")[0]
        for window in launched:
            # The Open panel goes with Escape, an empty untitled document with ⌘W (nothing was typed: no Save sheet).
            mcp.call("key", server=srv, window_id=window["windowID"], chord="escape" if window["title"] == "開く" else "cmd+w")
        return doc

    if args.prepare and args.editor == "keyprobe":
        if SERVERS[srv][0] != "mac":
            raise SystemExit("--prepare leaves the probe running between two runs: only a Mac server's probe can be taken over (--probe-id); "
                             "for a Windows server run once and open the window when asked")
        probe = probe_for(srv, time.strftime("%H%M%S"), host=args.ssh)
        probe.start()
        print(f"PREPARED key probe {probe.run_id}: open the window '{probe.title}' on the target (tap 更新 in the window list first), click into it, "
              f"then run: hid_keys_check.py --target {args.target} --probe-id {probe.run_id} --close", flush=True)
        return

    if args.prepare:
        with McpClient.installed(timeout=60) as mcp:
            doc = make_doc(mcp)
        print(f"PREPARED document id {doc['windowID']} '{doc['title']}': open it on the target (tap 更新 in the window list first), "
              f"click into it, then run: hid_keys_check.py --target {args.target} --window-id {doc['windowID']} --close", flush=True)
        return

    target_name = device_name(args.target)
    serial = android_serial(args.target) if args.target in ANDROID_TARGETS else None
    with Run(f"hid-keys-{target_name}") as t, McpClient.installed(timeout=60) as mcp, Ledger(log=t.log) as owned, \
            CometKeyboard.from_env(enable_lang_keys=True) as kb:   # Lang1..5 need scripts/comet/patch-lang-keys.sh on the Comet
        t.phase("target and preconditions")
        kb.expect_target(args.target, confirm=args.confirm == args.target)
        t.check("the Comet's keyboard is plugged into " + args.target, True)
        if args.target == "local-mac":
            guard_front_app(kb)
            t.check("every key-down first checks that the DeskMelt client is in front (this Mac's own keyboard focus)", True)
        if args.target in ANDROID_TARGETS:
            remap = subprocess.run([ADB, "-s", serial, "shell", "run-as com.dmng.deskmelt.android cat files/key_remap.json"],
                                   capture_output=True, text=True).stdout.strip().replace(" ", "")
            t.check("the app's key remapping is empty", remap in ("", '{"macServer":[],"windowsServer":[]}'), remap[:120])
            meta = subprocess.run([ADB, "-s", serial, "shell", "settings", "get", "system", "is_custom_shortcut_effective"],
                                  capture_output=True, text=True).stdout.strip()
            if meta not in ("0", "null"):    # HyperOS swallows chords with Meta; the test device is kept at 0 (docs/ref/android-client.md)
                subprocess.run([ADB, "-s", serial, "shell", "settings", "put", "system", "is_custom_shortcut_effective", "0"], capture_output=True)
            t.check("HyperOS passes Meta to the app (is_custom_shortcut_effective 0)", True, f"was {meta!r}")

        probe = None
        if args.editor == "keyprobe":
            t.phase("the key probe")
            probe = probe_for(srv, args.probe_id or time.strftime("%H%M%S"),
                              host=args.ssh, ledger=owned if (not args.probe_id or args.close) else None, log=t.log)
            if args.probe_id:
                probe.attach()
            else:
                probe.start()   # builds / uploads, launches, and checks its self-report: typing aids off, undo on, both input sources there
            # What the probe recorded is kept as evidence (the ledger runs this before the probe is stopped and its folder removed).
            owned.add("the probe's events", lambda: pathlib.Path(t.dir, "probe-events.jsonl").write_text(
                "".join(json.dumps(e, ensure_ascii=False) + "\n" for e in probe.events()), encoding="utf-8"))
            t.check("the key probe is up and fit for a check", True, f"{probe.ready.get('platform')} window {probe.ready.get('windowNumber')}")
            t.note("probe", {k: v for k, v in probe.ready.items() if k not in ("sources", "typingAids", "globalDefaults")})
            wid = probe.ready["windowNumber"]
            doc = {"title": probe.title}
            doc_text = lambda _wid: probe.text()
            set_text = lambda _wid, value: probe.clear()   # it is only ever set to ""
            opened_pattern = probe.opened_log_pattern()
        else:
            aids = ("NSAutomaticCapitalizationEnabled", "NSAutomaticPeriodSubstitutionEnabled", "NSAutomaticSpellingCorrectionEnabled",
                    "NSAutomaticQuoteSubstitutionEnabled", "NSAutomaticDashSubstitutionEnabled", "NSAutomaticTextCompletionEnabled",
                    "NSAutomaticInlinePredictionEnabled")
            states = ssh("; ".join(f"defaults read -g {k} 2>/dev/null || echo missing" for k in aids)).split()
            # With these on, TextEdit capitalises, swaps quotes and (the inline prediction bubble) swallows the first ← / → after typing.
            t.check("mac-vm's typing aids are off (defaults write -g <key> -bool false)", states == ["0"] * len(aids), " ".join(states))

            def windows():
                return mcp.call("windows", server=srv, app="TextEdit").require_ok().data["windows"]

            def doc_text(wid):
                nodes = mcp.call("snapshot", server=srv, window_id=wid, format="json", max_nodes=250).require_ok().data["nodes"]
                return next((n.get("value") for n in nodes if n.get("role") == "textArea"), "") or ""

            def set_text(wid, value):
                mcp.call("element_action", server=srv, window_id=wid, action="setValue", selector={"role": "textArea"}, value=value).require_ok()

            t.phase("the TextEdit document")
            if args.window_id:
                doc = next((w for w in windows() if w["windowID"] == args.window_id), None)
                t.check(f"document {args.window_id} exists on mac-vm", doc is not None)
                if doc is None:
                    return
                wid = args.window_id
            else:
                doc = make_doc(mcp)
                wid = doc["windowID"]

            def close_doc():
                close_textedit_doc.close_document(mcp, srv, wid)   # only this document's own Save sheet is pressed
            if not args.window_id or args.close:
                owned.add(f"TextEdit document {wid}", close_doc)
            t.note("document", f"{wid} ({doc['title']})")

            opened_pattern = f"window {wid}: close button"

        t.phase(f"waiting for the window to be opened on {args.target}")
        print(f"READY? open the {srv} window '{doc['title']}' (id {wid}) on the {args.target} and click into it; waiting up to {args.ready_timeout} s", flush=True)

        def opened():
            # "[session] stream N window <id>: close button …" is written when a client starts the stream; a thumbnail line
            # ("[catalog] thumbnail of window <id>: …") only means that a client listed the window.
            logs = mcp.call("server_logs", server=srv, since_seconds=7200 if (args.window_id or args.probe_id) else args.ready_timeout + 30,   # a document made by --prepare may have been opened long ago
                            
                            contains=opened_pattern).require_ok().data
            return bool(logs.get("lines"))
        try:
            wait_until(opened, args.ready_timeout, interval=3, what="the window opened on the target")
            t.check("the window is open on the target (mac-vm's stream log)", True)
        except TimeoutError as e:
            t.check("the window is open on the target (mac-vm's stream log)", False, str(e))
            return
        time.sleep(1.0)

        if args.matrix:
            import hid_matrix
            data = key_matrix.load()
            rows = hid_matrix.select_rows(data, set(args.rows.split(",")) if args.rows else None)
            t.check("there are rows to run", bool(rows), args.rows or "all")
            runner = hid_matrix.MatrixRunner(
                t=t, kb=kb, mcp=mcp, srv=srv, wid=wid, target=args.target, doc_text=doc_text, set_text=set_text, ssh=ssh,
                adb=ADB if args.target in ANDROID_TARGETS else None, serial=serial,
                windows_host=device_value(args.target, "ssh") if args.target in WINDOWS_TARGETS else None, run_dir=t.dir,
                expect_layout=args.expect_layout, probe=probe, server_platform=SERVERS[srv][0],
                record=args.record, ps=(lambda script: ps(device_value(args.target, "ssh"), script, log=t.log))
                if args.target in WINDOWS_TARGETS else None,
                app_shell=(lambda command, input=None: subprocess.run(
                    [ADB, "-s", serial, "shell", f"run-as com.dmng.deskmelt.android {command}"], input=input,
                    capture_output=True, text=True, timeout=30).stdout)
                if args.target in ANDROID_TARGETS else None,
                app_files=hid_matrix.IOSAppFiles(device_value("ipad", "devicectl")) if args.target == "ipad" and args.record else None)
            results = runner.run(rows) if rows else {}
            context = {"expectLayout": args.expect_layout, "server": srv}
            if args.target in ANDROID_TARGETS:      # the client's keyboard layout setting decides which symbols the server types
                settings = subprocess.run([ADB, "-s", serial, "shell", "run-as com.dmng.deskmelt.android cat files/settings.json"],
                                          capture_output=True, text=True).stdout
                found = re.search(r'"keyboardLayout"\s*:\s*"(\w+)"', settings)
                context["keyboardLayout"] = found.group(1) if found else "unknown"
            path = hid_matrix.write_result(hid_matrix.machine_column(target_name, srv), results, context=context,
                                           suffix="-ansi" if args.expect_layout == "ansi" else "") if results else None
            kb.write_events(pathlib.Path(t.dir, "hid-events.jsonl"))
            if path:
                t.artifact(path)
                print(f"matrix result: {path}  (put it into the table: python3 -I scripts/key_matrix.py merge {path})", flush=True)
            return

        t.phase("plain characters")
        kb.tap("7", hold_ms=60); time.sleep(0.4); kb.tap("8", hold_ms=60); time.sleep(0.8)
        t.check("7 and 8 typed", doc_text(wid) == "78", repr(doc_text(wid)))

        t.phase("⌘ shortcuts")
        for chord in (f"{cmd}+a", f"{cmd}+c", "right", f"{cmd}+v"):
            kb.chord(chord, **SHORT) if "+" in chord else kb.tap(chord, hold_ms=60)
            time.sleep(0.8)
        t.check(f"select all / copy / paste ({cmd}+a, c, v)", doc_text(wid) == "7878", repr(doc_text(wid)))
        kb.chord(f"{cmd}+left", **SHORT); time.sleep(0.8); kb.tap("5", hold_ms=60); time.sleep(0.8)
        t.check(f"{cmd}+left moves to the line start", doc_text(wid) == "57878", repr(doc_text(wid)))
        kb.chord(f"{cmd}+z", **SHORT); time.sleep(0.8)
        t.check(f"{cmd}+z undoes the typing", doc_text(wid) == "7878", repr(doc_text(wid)))

        if not args.skip_ime:
            t.phase("input method keys (the server's input source)")
            keys, expected = ime_plan(args.target)

            def send_ime_keys():
                for k in keys:
                    if isinstance(k, tuple):
                        kb.tap(k[1], hold_ms=60); time.sleep(k[2]); kb.tap(k[1], hold_ms=60)
                    else:
                        kb.tap(k, hold_ms=60)
                    time.sleep(1.6)

            if probe is not None:
                # The probe reports each change of its input source itself (an event with a sequence number): no watcher tool.
                probe.set_source("abc")
                since = probe.last_seq()
                send_ime_keys()
                time.sleep(1.5)
                names = {"abc": "ABC", "japanese": "Japanese"}
                changes = [e for e in probe.events(since) if e["kind"] == "source"]
                states = ["ABC"] + [names.get(e["mode"], e["mode"]) for e in changes]
                pathlib.Path(t.dir, "tis.log").write_text("".join(f"{e['t_ms']:7} {e['mode']}\n" for e in changes), encoding="utf-8")
                probe.set_source("abc")
            else:
                ssh("cat > /tmp/dm_hid_watch.swift && swiftc -O -o /tmp/dm_hid_watch /tmp/dm_hid_watch.swift 2>&1 | grep -v warning | head -3",
                    stdin=TIS_SWIFT.read_text())
                owned.add("tis tool", lambda: ssh("rm -f /tmp/dm_hid_watch /tmp/dm_hid_watch.swift /tmp/dm_hid_watch.log"))
                seconds = 6 + 2 * len(keys) + 4
                subprocess.Popen(["ssh", "-o", "BatchMode=yes", args.ssh, f"nohup /tmp/dm_hid_watch {seconds} > /tmp/dm_hid_watch.log 2>&1 &"])
                time.sleep(2.5)
                send_ime_keys()
                time.sleep(max(0, seconds - (6 + 1.6 * len(keys))) + 1.5)
                log = ssh("cat /tmp/dm_hid_watch.log")
                pathlib.Path(t.dir, "tis.log").write_text(log, encoding="utf-8")
                states = tis_states(log)
            t.check("the input source starts on ABC", bool(states) and states[0] == "ABC", str(states[:1]))
            t.check(f"the input source follows {', '.join(expected)}", states[1:] == expected, f"{states}")
            t.check("the input source ends on ABC", bool(states) and states[-1] == "ABC")

        kb.write_events(pathlib.Path(t.dir, "hid-events.jsonl"))
        t.artifact(pathlib.Path(t.dir, "hid-events.jsonl"))


if __name__ == "__main__":
    main()
