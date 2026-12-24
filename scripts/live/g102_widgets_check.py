#!/usr/bin/env python3
"""G-102 live check of a server's desktop widgets (protocol 29) with a raw protocol client.

  python3 -I scripts/live/g102_widgets_check.py --host mac.example.ts.net                 # a Mac server
  python3 -I scripts/live/g102_widgets_check.py --host windows.example.ts.net --windows # a Windows server

Mac server: the `widgets` capability, `listWidgets` gives a list with a generation and keys `<AXIdentifier>#WxH#n`, the
pictures at scale 1 and 2 are JPEGs of the listed size times the scale (or the display's own scale when it is lower), a
request of an old generation or of a window ID that is not listed gets no picture, `openStream` on a widget's window ID opens
nothing, and the connection stays up. Windows server: no `widgets` capability, an empty list, no picture, the connection
stays up. Nothing on the server is changed: the client only lists and takes pictures. Prints one line per check."""
import argparse
import pathlib
import re
import struct
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
from testlib import RawClient  # noqa: E402

KEY = re.compile(r"^widget-local:.+#\d+x\d+#\d+$")
results = []


def check(name, ok, detail=""):
    results.append(ok)
    print(f"{'PASS' if ok else 'FAIL'} {name}" + (f": {detail}" if detail else ""), flush=True)


def jpeg_size(data):
    """(width, height) from a JPEG's SOF marker."""
    i = 2
    while i + 9 < len(data):
        if data[i] != 0xFF:
            i += 1
            continue
        marker = data[i + 1]
        length = struct.unpack(">H", data[i + 2:i + 4])[0]
        if 0xC0 <= marker <= 0xCF and marker not in (0xC4, 0xC8, 0xCC):
            height, width = struct.unpack(">HH", data[i + 5:i + 9])
            return width, height
        i += 2 + length
    return None


def decode(b64):
    import base64
    return base64.b64decode(b64)


def list_widgets(raw):
    before = time.monotonic()
    raw.send("listWidgets", {})
    found = None
    end = time.monotonic() + 10
    while time.monotonic() < end and found is None:
        with raw.lock:
            for ts, m in raw.messages:
                if ts >= before and "widgetList" in m:
                    found = m["widgetList"]["_0"]
        time.sleep(0.05)
    return found


def pictures(raw, generation, window_ids, scale):
    before = time.monotonic()
    raw.send("requestWidgetPictures", {"_0": {"generation": generation, "windowIDs": window_ids, "scale": scale}})
    end = time.monotonic() + 15
    while time.monotonic() < end:
        with raw.lock:
            for ts, m in raw.messages:
                if ts >= before and "widgetPictures" in m:
                    return m["widgetPictures"]["_0"], time.monotonic() - before
        time.sleep(0.05)
    return None, None


def answers_without_pictures(answer, window_ids):
    """An answer with one entry per requested window, in the request's order, none with a picture (an empty list fails)."""
    return (answer is not None and [p["windowID"] for p in answer["pictures"]] == window_ids
            and all("jpeg" not in p for p in answer["pictures"]))


def still_connected(raw):
    before = time.monotonic()
    raw.send("ping", {"clientTime": time.monotonic_ns()})
    end = time.monotonic() + 5
    while time.monotonic() < end:
        with raw.lock:
            if any(ts >= before and "pong" in m for ts, m in raw.messages):
                return True
        time.sleep(0.05)
    return False


def mac(raw):
    check("capability widgets", "widgets" in raw.capabilities())
    listed = list_widgets(raw)
    check("widgetList answers", listed is not None)
    if listed is None:
        return
    widgets = listed["widgets"]
    print(f"     generation {listed['generation']}, {len(widgets)} widgets: "
          + ", ".join(f"{w['appName']}/{w['title']} {w['size'][0]:g}x{w['size'][1]:g}" for w in widgets), flush=True)
    check("keys are <identifier>#WxH#n and unique", all(KEY.match(w["key"]) for w in widgets)
          and len({w["key"] for w in widgets}) == len(widgets), "; ".join(w["key"] for w in widgets if not KEY.match(w["key"])))
    if not widgets:
        print("     no widget on this server: the picture checks are skipped", flush=True)
        return
    ids = [w["windowID"] for w in widgets]
    sizes = {}
    for scale in (1, 2):
        answer, seconds = pictures(raw, listed["generation"], ids, scale)
        check(f"pictures at scale {scale} answer", answer is not None and answer["generation"] == listed["generation"]
              and [p["windowID"] for p in answer["pictures"]] == ids, f"{seconds:.2f} s" if seconds else "no answer")
        if answer is None:
            continue
        answered = [p["windowID"] for p in answer["pictures"]]
        if answered != ids:
            # zip would check only the pictures that came, and none at all for an empty answer (F15).
            check(f"picture sizes at scale {scale}", False, f"answer names {answered}, asked for {ids}")
            continue
        bad = []
        for widget, picture in zip(widgets, answer["pictures"]):
            if "jpeg" not in picture:
                bad.append(f"{widget['windowID']}: no picture")
                continue
            got = jpeg_size(decode(picture["jpeg"]))
            sizes[(widget["windowID"], scale)] = got
            want = [(round(widget["size"][0] * s), round(widget["size"][1] * s)) for s in sorted({1, scale})]
            if got not in want:
                bad.append(f"{widget['windowID']}: {got} not in {want}")
        check(f"picture sizes at scale {scale}", not bad, "; ".join(bad) or ", ".join(f"{k[0]}={v[0]}x{v[1]}" for k, v in sizes.items() if k[1] == scale))
    old, _ = pictures(raw, listed["generation"] - 1, ids[:1], 1)
    check("an old generation gets no picture", answers_without_pictures(old, ids[:1]), str(old))
    unknown, _ = pictures(raw, listed["generation"], [0x7FFF_FFF0], 1)
    check("an unlisted window ID gets no picture", answers_without_pictures(unknown, [0x7FFF_FFF0]), str(unknown))
    stream, _ = raw.open_stream(ids[0], timeout=5)
    if stream is not None:
        raw.close_stream(stream)
    check("openStream on a widget opens nothing", stream is None)
    again = list_widgets(raw)
    check("a second list has the next generation", again is not None and again["generation"] == listed["generation"] + 1)
    if again is None:
        return
    started = time.monotonic()
    for _ in range(11):
        raw.send("requestWidgetPictures", {"_0": {"generation": again["generation"], "windowIDs": ids, "scale": 2}})
    end = time.monotonic() + 30
    count = 0
    while time.monotonic() < end and count < 11:
        with raw.lock:
            count = sum(1 for ts, m in raw.messages if ts >= started and "widgetPictures" in m)
        time.sleep(0.05)
    check("11 requests in a row get 11 answers", count == 11, f"{count} in {time.monotonic() - started:.2f} s")


def windows(raw):
    check("no widgets capability", "widgets" not in raw.capabilities())
    listed = list_widgets(raw)
    check("an empty widgetList", listed is not None and listed["widgets"] == [], str(listed))
    answer, _ = pictures(raw, 0, [1, 2], 2)
    check("no pictures", answers_without_pictures(answer, [1, 2]), str(answer))


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--host", required=True)
    parser.add_argument("--windows", action="store_true", help="the server is a Windows server")
    args = parser.parse_args()
    raw = RawClient(args.host, name="g102-widgets")
    try:
        (windows if args.windows else mac)(raw)
        check("the connection stays up", still_connected(raw))
    finally:
        raw.close()
    print(f"{sum(results)}/{len(results)} passed", flush=True)
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
