"""Regression checks for the local publication gate."""

import contextlib
import hashlib
import importlib.util
import io
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch
import zipfile


SPEC = importlib.util.spec_from_file_location("publication", Path(__file__).resolve().parents[1] / "check-publication.py")
publication = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(publication)


class PublicationChecksTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name).resolve()

    def test_reviewed_line_requires_matching_rule_path_and_content(self):
        source = self.root / "fixture.txt"
        line = b"reviewed fixture text"
        source.write_bytes(b"\n" + line + b"\n")
        finding = {"RuleID": "generic-password", "File": str(source), "StartLine": 2, "EndLine": 2}
        reviewed = {("generic-password", "fixture.txt", hashlib.sha256(line).hexdigest())}
        self.assertTrue(publication.reviewed_finding(finding, self.root, False, reviewed))
        source.write_bytes(b"\na changed fixture line\n")
        self.assertFalse(publication.reviewed_finding(finding, self.root, False, reviewed))

    def test_release_checks_all_hashes_and_scans_only_public_artifacts(self):
        public = self.root / "desktop.zip"
        public.write_bytes(b"archive")
        testing = self.root / "device-testing" / "phone.zip"
        testing.parent.mkdir()
        testing.write_bytes(b"test archive")
        (self.root / "SHA256SUMS").write_text("".join(
            f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.relative_to(self.root)}\n"
            for path in (public, testing)))
        self.assertEqual(publication.release_files(self.root), [public])
        testing.write_bytes(b"tampered")
        with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
            publication.release_files(self.root)

    def git(self, *args):
        return subprocess.run(["git", "-C", self.root, "-c", "user.name=t", "-c", "user.email=t@example.com", *args],
                              check=True, capture_output=True, text=True).stdout.strip()

    def quietly(self, check, *args, **options):
        output = io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            return check(*args, **options)

    def scratch(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        scratch = Path(directory.name).resolve()
        (scratch / "rules.toml").write_text("[extend]\nuseDefault = true\n")
        (scratch / "ignore").touch()
        return scratch

    def test_commit_range_ignores_markers_in_older_commits(self):
        self.git("init", "-q")
        for message in ("older, names lab-host", "clean", "newer, names LAB-HOST"):
            self.git("commit", "-q", "--allow-empty", "-m", message)
        scan, markers = publication.scan_history_markers, {"lab-host"}
        self.assertFalse(self.quietly(scan, self.root, markers))
        self.assertTrue(self.quietly(scan, self.root, markers, ("HEAD~2..HEAD~1",), "commits"))
        self.assertFalse(self.quietly(scan, self.root, markers, ("HEAD~1..HEAD",), "commits"))

    @unittest.skipUnless(all(map(shutil.which, publication.TOOLS)), "needs gitleaks and betterleaks")
    def test_secret_that_only_a_merge_commit_adds_is_found(self):
        self.git("init", "-q", "-b", "main")
        self.git("commit", "-q", "--allow-empty", "-m", "base")
        self.git("switch", "-q", "-c", "side")
        self.git("commit", "-q", "--allow-empty", "-m", "side")
        self.git("switch", "-q", "main")
        self.git("commit", "-q", "--allow-empty", "-m", "main")
        self.git("merge", "-q", "--no-commit", "--no-ff", "side")
        revisions = ("HEAD~1..HEAD",)
        (self.root / "note.txt").write_text("nothing here\n")
        self.git("add", "note.txt")
        self.git("commit", "-q", "-m", "merge")
        self.assertTrue(self.quietly(publication.scan_secrets, self.root, self.scratch(), True, revisions))
        # Put together here so that the scanners do not find it in this file.
        (self.root / "note.txt").write_text("token = " + "ghp_" + "x7Kq2mZp9RtV4bNc8LwYd3HsJf6GaEu1TiQo" + "\n")
        self.git("add", "note.txt")
        self.git("commit", "-q", "--amend", "-m", "merge")
        self.assertFalse(self.quietly(publication.scan_secrets, self.root, self.scratch(), True, revisions))

    @unittest.skipUnless(all(map(shutil.which, publication.TOOLS)), "needs gitleaks and betterleaks")
    def test_secret_in_a_commit_message_is_found(self):
        # Put together here so that the scanners do not find it in this file.
        secret = "token = " + "ghp_" + "x7Kq2mZp9RtV4bNc8LwYd3HsJf6GaEu1TiQo"
        self.git("init", "-q")
        self.git("commit", "-q", "--allow-empty", "-m", "base")
        self.git("commit", "-q", "--allow-empty", "-m", secret)
        self.git("commit", "-q", "--allow-empty", "-m", "clean")
        self.git("commit", "-q", "--allow-empty", "-m", "a change", "-m", secret)
        for name, revisions, is_clean in (("subject", ("HEAD~3..HEAD~2",), False), ("clean", ("HEAD~2..HEAD~1",), True),
                                          ("body", ("HEAD~1..HEAD",), False), ("none", ("HEAD..HEAD",), True),
                                          ("every commit", publication.ALL_REFS, False)):
            with self.subTest(name):
                result = self.quietly(publication.scan_commit_messages, self.root, self.scratch(), revisions)
                self.assertEqual(result, is_clean)

    @unittest.skipUnless(all(map(shutil.which, publication.TOOLS)), "needs gitleaks and betterleaks")
    def test_annotated_tag_messages_are_scanned_through_nested_tags(self):
        self.git("init", "-q")
        self.git("commit", "-q", "--allow-empty", "-m", "clean")
        self.git("tag", "light")
        self.git("tag", "-a", "clean", "-m", "Version 1")
        self.git("tag", "-a", "inner", "-m", "built on Lab-Host")
        self.git("tag", "-a", "outer", "-m", "Version 1", "inner")
        with patch.object(publication, "ROOT", self.root), patch.object(publication, "read_reviewed", return_value=set()):
            for tag, is_clean in (("light", True), ("clean", True), ("inner", False), ("outer", False)):
                with self.subTest(tag):
                    result = self.quietly(publication.scan_tags, [tag], self.scratch(), {"lab-host"})
                    self.assertEqual(result, is_clean)

    def test_tag_that_leads_to_a_blob_or_a_tree_is_refused(self):
        self.git("init", "-q")
        (self.root / "note.txt").write_text("nothing here\n")
        self.git("add", "note.txt")
        self.git("commit", "-q", "-m", "clean")
        self.git("tag", "-a", "blob", "-m", "Version 1", "HEAD:note.txt")
        self.git("tag", "tree", "HEAD^{tree}")
        with patch.object(publication, "ROOT", self.root):
            for tag in ("blob", "tree"):
                with self.subTest(tag), self.assertRaisesRegex(ValueError, "is not a commit"):
                    self.quietly(publication.scan_tags, [tag], self.scratch(), set())

    def test_ignore_file_in_the_checked_repository_stops_the_scan(self):
        for name in publication.IGNORE_FILES:
            path = self.root / name
            path.touch()
            with self.subTest(name), self.assertRaisesRegex(ValueError, "it hides findings"):
                publication.scan_secrets(self.root, self.scratch())
            path.unlink()

    def test_reviewed_findings_come_from_beside_the_checker(self):
        (self.root / "scripts").mkdir()
        (self.root / "scripts/betterleaks-reviewed.json").write_text('[{"rule": "r", "path": "own.txt", "sha256": "0"}]')
        with patch.object(publication, "ROOT", self.root):
            self.assertNotIn(("r", "own.txt", "0"), publication.read_reviewed())

    def test_release_files_reports_missing_public_artifacts(self):
        testing = self.root / "device-testing" / "phone.zip"
        testing.parent.mkdir()
        testing.write_bytes(b"test archive")
        (self.root / "SHA256SUMS").write_text(
            f"{hashlib.sha256(testing.read_bytes()).hexdigest()}  device-testing/phone.zip\n")
        with self.assertRaisesRegex(ValueError, "No public release artifacts"):
            publication.release_files(self.root)

    def test_markers_extract_ip_from_adb_serial_and_windows_user_home(self):
        markers = publication.markers_from_devices({
            "windows-pc": {
                "name": "winbox",
                "ssh": "alice@winbox",
                "client_path": r"C:\Users\alice\Desktop\deskmelt.exe",
            },
            "android-handheld": {
                "name": "handheld",
                "adb_serial": "100.64.10.20:38489",
            },
        })
        self.assertIn("100.64.10.20", markers)
        self.assertIn("100.64.10.20:38489", markers)
        self.assertIn(r"C:\Users\alice", markers)
        self.assertIn("C:\\Users\\alice\\", markers)
        self.assertIn("C:/Users/alice", markers)
        self.assertNotIn("handheld", markers)

    def test_require_local_config_fails_when_files_are_missing(self):
        with patch.object(publication, "ROOT", self.root), \
             patch.dict(os.environ, {}, clear=False):
            os.environ.pop("DESKMELT_LIVE_TEST_CONFIG", None)
            markers, loaded, missing = publication.local_markers(require_local_config=False)
            self.assertEqual(loaded, [])
            self.assertEqual(missing, ["LiveTest.local.json", "Publication.local.txt"])
            self.assertIn(str(Path.home()), markers)
            with self.assertRaisesRegex(ValueError, "Required local publication config missing"):
                publication.local_markers(require_local_config=True)

    def test_check_release_metadata_rejects_appledouble_entries(self):
        clean_zip = self.root / "clean.zip"
        with zipfile.ZipFile(clean_zip, "w") as archive:
            archive.writestr("DeskMelt.app/Contents/Info.plist", b"plist")
        self.assertTrue(publication.check_release_metadata([clean_zip]))

        dirty_zip = self.root / "dirty.zip"
        with zipfile.ZipFile(dirty_zip, "w") as archive:
            archive.writestr("DeskMelt.app/Contents/Resources/._ProxyBadge.png", b"xattr")
        errors = io.StringIO()
        with contextlib.redirect_stderr(errors):
            self.assertFalse(publication.check_release_metadata([dirty_zip]))
        self.assertIn("dirty.zip!DeskMelt.app/Contents/Resources/._ProxyBadge.png", errors.getvalue())

    def test_check_release_metadata_rejects_ds_store_and_looks_inside_nested_archives(self):
        finder_zip = self.root / "finder.zip"
        with zipfile.ZipFile(finder_zip, "w") as archive:
            archive.writestr("DeskMelt.app/Contents/.DS_Store", b"finder")
        nested = io.BytesIO()
        with zipfile.ZipFile(nested, "w") as inner:
            inner.writestr("Payload/._DeskMelt", b"xattr")
        outer_zip = self.root / "outer.zip"
        with zipfile.ZipFile(outer_zip, "w") as archive:
            archive.writestr("DeskMelt.ipa", nested.getvalue())
        errors = io.StringIO()
        with contextlib.redirect_stderr(errors):
            self.assertFalse(publication.check_release_metadata([finder_zip, outer_zip]))
        self.assertIn("finder.zip!DeskMelt.app/Contents/.DS_Store", errors.getvalue())
        self.assertIn("outer.zip!DeskMelt.ipa!Payload/._DeskMelt", errors.getvalue())
