#!/usr/bin/env python3
"""Closes a TextEdit document the tests made (mac-vm) without saving it: ⌘W, then "Don't Save" in the Save sheet.

  python3 -I scripts/live/close_textedit_doc.py WINDOW_ID [WINDOW_ID ...] [--server mac-vm]

The MCP `close_window` alone leaves the document open with a Save sheet when it has been typed into (2026-11-25: ten of them
stayed on mac-vm). `hid_keys_check.py --close` does the same as this. Only the IDs given are touched."""
import argparse
import pathlib
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[0]))
from testlib import McpClient  # noqa: E402
from testlib.lab import device_name  # noqa: E402


SAVE_SHEET_TITLE = "保存"


def sheets_of_document(windows, window_id, before):
    """The Save sheets that belong to the document `window_id` and to nothing else (a user's own unsaved document may have one open).
    With the window list's `parentWindowID` the sheets whose parent is the document. Without it (the current server sends none) the
    owner cannot be proved from a sheet alone, so a sheet counts only when the document is the one TextEdit window there was before the
    ⌘W (nothing else could own a sheet) and no other non-sheet window has appeared since: then the one sheet that did not exist
    before is its. With another document around, or two new sheets, none is returned: nothing is discarded by guessing."""
    sheets = [w for w in windows if w["title"] == SAVE_SHEET_TITLE]
    if any("parentWindowID" in w for w in windows):
        return [w for w in sheets if w.get("parentWindowID") == window_id]
    ids_before = {w["windowID"] for w in before}
    others = lambda listing: [w for w in listing if w["title"] != SAVE_SHEET_TITLE and w["windowID"] != window_id]  # noqa: E731
    if others(before) or [w for w in others(windows) if w["windowID"] not in ids_before]:
        return []
    new = [w for w in sheets if w["windowID"] not in ids_before]
    return new if len(new) == 1 else []


def close_document(mcp, server, window_id):
    """⌘W, then the Save sheet of this document: Don't Save. Returns whether the window is gone afterwards.
    Nothing is sent when the document does not exist; only a sheet that belongs to it is pressed."""
    before = mcp.call("windows", server=server, app="TextEdit").require_ok().data["windows"]
    if all(window["windowID"] != window_id for window in before):
        return False
    mcp.call("key", server=server, window_id=window_id, chord="cmd+w")
    time.sleep(1.0)
    windows = mcp.call("windows", server=server, app="TextEdit").require_ok().data["windows"]
    for window in sheets_of_document(windows, window_id, before):
        mcp.call("element_action", server=server, window_id=window["windowID"], action="press", selector={"identifier": "DontSaveButton"})
    time.sleep(0.5)
    remaining = mcp.call("windows", server=server, app="TextEdit").require_ok().data["windows"]
    return all(window["windowID"] != window_id for window in remaining)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("window_ids", nargs="+", type=int)
    parser.add_argument("--server", type=device_name, default=device_name("mac-vm"))
    args = parser.parse_args()
    with McpClient.installed(timeout=60) as mcp:
        failed = [wid for wid in args.window_ids if not close_document(mcp, args.server, wid)]
    for wid in args.window_ids:
        print(f"{wid}: {'still open' if wid in failed else 'closed'}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
