"""Offline tests of scripts/check-logic-parity.py (run: python3 -B -m unittest discover -s scripts/parity-tests -v)."""

import importlib.util
import json
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent.parent / "check-logic-parity.py"
spec = importlib.util.spec_from_file_location("check_logic_parity", SCRIPT)
parity = importlib.util.module_from_spec(spec)
spec.loader.exec_module(parity)


class Repo:
    """A throwaway tree with a registry and two twin files."""

    def __init__(self, directory: Path):
        self.root = directory
        self.write("Packages/DeskMeltKit/Sources/Twin.swift", "// parity: P-twin\nenum Twin {}\n")
        self.write("Apps/DeskMeltRust/src/twin.rs", "// parity: P-twin\npub fn twin() {}\n")
        self.write("Packages/DeskMeltKit/Tests/Fixtures/twin/cases.json", "[]\n")
        self.registry([self.entry()])

    @staticmethod
    def entry(**changes):
        entry = {
            "id": "P-twin", "status": "fixture", "fixtures": ["twin/cases.json"],
            "swift": [{"path": "Packages/DeskMeltKit/Sources/Twin.swift", "symbol": "Twin"}],
            "rust": [{"path": "Apps/DeskMeltRust/src/twin.rs", "symbol": "twin"}],
        }
        entry.update(changes)
        return entry

    def write(self, relative: str, text: str):
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def registry(self, entries):
        self.write(parity.REGISTRY.as_posix(), json.dumps({"version": 1, "entries": entries}))

    def errors(self):
        entries, errors = parity.load_registry(self.root)
        return errors + parity.check_entries(self.root, entries) + parity.check_markers(self.root, entries)

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.root, check=True, capture_output=True)

    def commit(self, message):
        self.git("add", "-A")
        self.git("-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-qm", message)


class CheckLogicParityTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.repo = Repo(Path(self.temp.name))

    def tearDown(self):
        self.temp.cleanup()

    def test_a_consistent_tree_has_no_errors(self):
        self.assertEqual(self.repo.errors(), [])

    def test_a_missing_marker_is_an_error(self):
        self.repo.write("Apps/DeskMeltRust/src/twin.rs", "pub fn twin() {}\n")
        self.assertIn("P-twin: no 'parity: P-twin' marker in Apps/DeskMeltRust/src/twin.rs", self.repo.errors())

    def test_a_missing_symbol_is_an_error(self):
        self.repo.write("Apps/DeskMeltRust/src/twin.rs", "// parity: P-twin\npub fn renamed() {}\n")
        self.assertTrue(any("symbol 'twin' not found" in error for error in self.repo.errors()))

    def test_a_marker_for_an_unknown_or_unlisted_entry_is_an_error(self):
        self.repo.write("Apps/DeskMeltRust/src/other.rs", "// parity: P-twin\n// parity: P-ghost\n")
        errors = self.repo.errors()
        self.assertIn("Apps/DeskMeltRust/src/other.rs: marker for unknown entry P-ghost", errors)
        self.assertIn("Apps/DeskMeltRust/src/other.rs: marker P-twin, but the entry does not list this file", errors)

    def test_status_rules(self):
        self.repo.registry([self.repo.entry(fixtures=["twin/missing.json"])])
        self.assertTrue(any("missing fixture" in error for error in self.repo.errors()))
        self.repo.registry([self.repo.entry(status="untested", fixtures=[])])
        self.assertIn("P-twin: status untested needs a reason", self.repo.errors())
        self.repo.registry([self.repo.entry(status="intended", fixtures=[], reason="OS conventions differ")])
        self.assertEqual(self.repo.errors(), [])

    def test_one_language_is_not_a_pair(self):
        entry = self.repo.entry()
        del entry["rust"]
        self.repo.registry([entry])
        self.assertIn("P-twin: needs at least two languages", self.repo.errors())

    def test_diff_reports_a_one_sided_commit_but_not_a_paired_one(self):
        self.repo.git("init", "-q")
        self.repo.commit("start")
        self.repo.write("Packages/DeskMeltKit/Sources/Twin.swift", "// parity: P-twin\nenum Twin { case a }\n")
        self.repo.commit("swift only")
        self.repo.write("Apps/DeskMeltRust/src/twin.rs", "// parity: P-twin\npub fn twin() { 1; }\n")
        self.repo.write("Packages/DeskMeltKit/Sources/Twin.swift", "// parity: P-twin\nenum Twin { case b }\n")
        self.repo.commit("both")
        self.repo.write("Packages/DeskMeltKit/Sources/Twin.swift", "// parity: P-twin\nenum Twin { case c }\n")
        self.repo.write("Packages/DeskMeltKit/Tests/Fixtures/twin/cases.json", "[1]\n")
        self.repo.commit("swift and fixture")
        self.repo.write("Packages/DeskMeltKit/Tests/Fixtures/twin/cases.json", "[2]\n")
        self.repo.commit("fixture only")
        entries, _ = parity.load_registry(self.repo.root)
        warnings = parity.one_sided_changes(entries, parity.commits_in(self.repo.root, "HEAD~4..HEAD"))
        self.assertEqual(len(warnings), 3, warnings)
        self.assertIn("'swift only': P-twin changed in swift but not in rust", warnings[0])
        # The other side reads the same fixture and has to follow it (review R12).
        self.assertIn("'swift and fixture': P-twin changed in swift and its fixture but not in rust", warnings[1])
        self.assertIn("'fixture only': P-twin fixture changed without either side", warnings[2])

    def test_a_table_swift_writes_changes_with_swift_alone(self):
        self.repo.registry([self.repo.entry(generatedBy="swift")])
        self.repo.git("init", "-q")
        self.repo.commit("start")
        self.repo.write("Packages/DeskMeltKit/Sources/Twin.swift", "// parity: P-twin\nenum Twin { case c }\n")
        self.repo.write("Packages/DeskMeltKit/Tests/Fixtures/twin/cases.json", "[1]\n")
        self.repo.commit("swift and its table")
        entries, _ = parity.load_registry(self.repo.root)
        self.assertEqual(parity.one_sided_changes(entries, parity.commits_in(self.repo.root, "HEAD~1..HEAD")), [])

    def test_a_shared_fixture_is_not_reported_for_the_entries_that_did_not_need_it(self):
        self.repo.write("Packages/DeskMeltKit/Sources/Other.swift", "// parity: P-other\nenum Other {}\n")
        self.repo.write("Apps/DeskMeltRust/src/other.rs", "// parity: P-other\npub fn other() {}\n")
        other = self.repo.entry(id="P-other", swift=[{"path": "Packages/DeskMeltKit/Sources/Other.swift", "symbol": "Other"}],
                                rust=[{"path": "Apps/DeskMeltRust/src/other.rs", "symbol": "other"}])
        self.repo.registry([self.repo.entry(), other])
        self.repo.git("init", "-q")
        self.repo.commit("start")
        self.repo.write("Packages/DeskMeltKit/Sources/Twin.swift", "// parity: P-twin\nenum Twin { case c }\n")
        self.repo.write("Apps/DeskMeltRust/src/twin.rs", "// parity: P-twin\npub fn twin() { 2; }\n")
        self.repo.write("Packages/DeskMeltKit/Tests/Fixtures/twin/cases.json", "[1]\n")
        self.repo.commit("twin and the shared fixture")
        entries, _ = parity.load_registry(self.repo.root)
        self.assertEqual(parity.one_sided_changes(entries, parity.commits_in(self.repo.root, "HEAD~1..HEAD")), [])

    def test_fixture_paths_match_on_a_boundary(self):
        self.assertTrue(parity.touches_fixture("Packages/DeskMeltKit/Tests/Fixtures/twin/cases.json", "twin/cases.json"))
        self.assertTrue(parity.touches_fixture("Packages/DeskMeltKit/Tests/Fixtures/protocol/a.json", "protocol"))
        self.assertFalse(parity.touches_fixture("Packages/DeskMeltKit/Tests/Fixtures/protocol-extra/a.json", "protocol"))

    def test_an_entry_that_cannot_be_read_is_reported_not_checked(self):
        self.repo.registry([self.repo.entry(rust=["not an item"])])
        errors = self.repo.errors()
        self.assertTrue(any("each rust item needs path and symbol" in error for error in errors), errors)


if __name__ == "__main__":
    unittest.main()
