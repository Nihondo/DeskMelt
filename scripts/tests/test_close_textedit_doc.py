import pathlib
import sys
import unittest
from unittest.mock import patch

HERE = pathlib.Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parents[0]), str(HERE.parents[0] / "live")]
import close_textedit_doc  # noqa: E402


class FakeMcp:
    """Answers `windows` from a script (one list per call) and records the `element_action` presses."""

    def __init__(self, lists):
        self.lists = list(lists)
        self.pressed = []
        self.keys = []

    def call(self, tool, **kwargs):
        if tool == "element_action":
            self.pressed.append(kwargs["window_id"])
        if tool == "key":
            self.keys.append(kwargs["window_id"])
        if tool == "windows":
            self.data = {"windows": self.lists.pop(0) if len(self.lists) > 1 else self.lists[0]}
        return self

    def require_ok(self):
        return self


def doc(window_id=10):
    return {"windowID": window_id, "title": "DM-test"}


def sheet(window_id, parent=None):
    window = {"windowID": window_id, "title": "保存"}
    if parent is not None:
        window["parentWindowID"] = parent
    return window


class CloseDocumentTests(unittest.TestCase):
    def close(self, lists):
        mcp = FakeMcp(lists)
        with patch.object(close_textedit_doc.time, "sleep"):
            result = close_textedit_doc.close_document(mcp, "mac-vm", 10)
        return mcp, result

    def test_only_the_sheet_whose_parent_is_the_document_is_pressed(self):
        mcp, _ = self.close([[doc(), sheet(20, 999)], [sheet(20, 999), sheet(30, 10)], [sheet(20, 999)]])
        self.assertEqual(mcp.pressed, [30])

    def test_a_foreign_sheet_is_left_alone_when_the_document_has_none(self):
        mcp, result = self.close([[doc(), sheet(20, 999)], [sheet(20, 999)]])
        self.assertEqual(mcp.pressed, [])
        self.assertTrue(result)

    def test_an_unknown_document_sends_nothing(self):
        mcp, result = self.close([[sheet(20, 999)]])
        self.assertEqual((mcp.keys, mcp.pressed, result), ([], [], False))

    def test_without_parent_ids_only_the_one_new_sheet_is_pressed(self):
        mcp, _ = self.close([[doc(), sheet(20)], [sheet(20), sheet(30)], [sheet(20)]])
        self.assertEqual(mcp.pressed, [30])

    def test_without_parent_ids_a_sheet_of_another_document_that_appears_meanwhile_is_not_pressed(self):
        mcp, _ = self.close([[doc(), doc(99)], [doc(99), sheet(30)], [doc(99), sheet(30)]])
        self.assertEqual(mcp.pressed, [])

    def test_without_parent_ids_a_new_document_and_its_sheet_are_not_pressed(self):
        mcp, _ = self.close([[doc()], [doc(99), sheet(30)], [doc(99), sheet(30)]])
        self.assertEqual(mcp.pressed, [])

    def test_without_parent_ids_two_new_sheets_are_not_guessed(self):
        mcp, _ = self.close([[doc(), sheet(20)], [sheet(20), sheet(30), sheet(40)], [sheet(20)]])
        self.assertEqual(mcp.pressed, [])


if __name__ == "__main__":
    unittest.main()
