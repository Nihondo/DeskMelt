import copy
import pathlib
import sys
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
sys.path.insert(0, str(ROOT / "scripts/tests"))
import key_matrix  # noqa: E402
from key_matrix_fixture import fixture  # noqa: E402


class KeyMatrixTests(unittest.TestCase):
    def setUp(self):
        self.data = fixture()

    def test_the_test_data_is_consistent(self):
        self.assertEqual(key_matrix.validate(self.data), [])

    @unittest.skipUnless(key_matrix.SOURCE.exists(), "docs/ref/key-matrix.json is in the local (git-ignored) docs")
    def test_the_real_file_is_consistent(self):
        self.assertEqual(key_matrix.validate(key_matrix.load()), [])

    def test_a_missing_data_file_says_where_it_should_be(self):
        with self.assertRaises(SystemExit) as caught:
            key_matrix.load("/nonexistent/key-matrix.json")
        self.assertIn("key-matrix.json", str(caught.exception))

    def test_validate_catches_bad_cells(self):
        bad = copy.deepcopy(self.data)
        row = bad["groups"][0]["rows"][0]
        row["cells"]["ipad"] = ["✔✔", "two marks only"]
        row["cells"]["nowhere"] = ["✔✔✔"]
        row["cells"]["android-tablet"] = ["✔✔Z"]
        problems = key_matrix.validate(bad)
        self.assertTrue(any("not 3 marks" in p for p in problems))
        self.assertTrue(any("unknown machine" in p for p in problems))
        self.assertTrue(any("'Z'" in p for p in problems))

    def test_duplicate_row_ids_are_reported(self):
        bad = copy.deepcopy(self.data)
        bad["groups"][0]["rows"].append(copy.deepcopy(bad["groups"][0]["rows"][0]))
        self.assertTrue(any("duplicate row id" in p for p in key_matrix.validate(bad)))

    def test_render_has_every_group_a_footnote_and_unknown_cells(self):
        text = key_matrix.render(self.data)
        for group in self.data["groups"]:
            self.assertIn(group["title"], text)
        self.assertIn("## 脚注", text)
        self.assertIn("✔✔✔[", text)          # a cell with a note
        self.assertIn(key_matrix.UNKNOWN, text)  # a machine without a cell
        self.assertNotIn("None", text)

    def test_counts_cover_all_cells(self):
        totals = key_matrix.counts(self.data)
        rows = sum(len(g["rows"]) for g in self.data["groups"])
        self.assertEqual(sum(totals.values()), rows * len(self.data["machines"]) * 3)


if __name__ == "__main__":
    unittest.main()
