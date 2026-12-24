"""Regression tests for path mapping and release archive checks."""

import contextlib
import importlib.util
import io
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile


SPEC = importlib.util.spec_from_file_location("build_paths", Path(__file__).resolve().parents[1] / "build-paths.py")
build_paths = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(build_paths)


class BuildPathTests(unittest.TestCase):
    def test_rust_prefix_with_spaces_is_still_one_flag(self):
        with patch.dict(os.environ, {"CARGO_ENCODED_RUSTFLAGS": "-C\x1fdebuginfo=1"}), \
             patch.object(build_paths.subprocess, "run") as run:
            run.return_value.returncode = 0
            self.assertEqual(build_paths.run_rust(["cargo", "build"], [("/work dir", "/build/DeskMelt")]), 0)
        self.assertEqual(run.call_args.kwargs["env"]["CARGO_ENCODED_RUSTFLAGS"].split("\x1f"),
                         ["-C", "debuginfo=1", "--remap-path-prefix=/work dir=/build/DeskMelt"])

    def test_check_scans_inside_a_packaged_apk_without_logging_the_path(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            apk = io.BytesIO()
            with zipfile.ZipFile(apk, "w") as android:
                android.writestr("lib/libtest.so", "/privatebuild/developer/file.rs".encode("utf-16-le"))
            artifact = root / "Android.zip"
            with zipfile.ZipFile(artifact, "w") as archive:
                archive.writestr("DeskMelt.apk", apk.getvalue())
            errors = io.StringIO()
            with contextlib.redirect_stderr(errors):
                self.assertEqual(build_paths.check_paths([artifact], [("/privatebuild/developer", "/build/home")]), 1)
            self.assertIn("Android.zip!DeskMelt.apk!lib/libtest.so", errors.getvalue())
            self.assertNotIn("/privatebuild/developer", errors.getvalue())
            self.assertEqual(build_paths.check_paths([artifact], [("/other/developer", "/build/home")]), 0)

    def test_check_scans_archive_entry_names(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            artifact = root / "bundle.zip"
            with zipfile.ZipFile(artifact, "w") as archive:
                archive.writestr("private-host-name/notes.txt", b"clean body")
            errors = io.StringIO()
            with contextlib.redirect_stderr(errors):
                self.assertEqual(
                    build_paths.check_paths([artifact], [("/other/developer", "/build/home")], ["private-host-name"]), 1)
            self.assertIn("bundle.zip!private-host-name/notes.txt", errors.getvalue())
