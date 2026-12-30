"""The symlink to the SSD that scripts/android-emulator.sh keeps in ~/Library/Caches."""

import os
from pathlib import Path
import subprocess
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "android-emulator.sh"


class SSDLinkTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        self.home = root / "home"
        self.ssd = root / "My SSD/DeskMeltAndroid"
        for name in ("avd", "system-images"):
            (self.ssd / name).mkdir(parents=True)
        self.link = self.home / "Library/Caches/DeskMelt/android-ssd"
        self.adb = root / "sdk/platform-tools/adb"
        self.adb.parent.mkdir(parents=True)
        self.adb.write_text("#!/bin/sh\n")
        self.adb.chmod(0o755)

    def run_script(self, command, ssd=None):
        env = {**os.environ, "HOME": str(self.home), "ANDROID_HOME": str(self.adb.parents[1]),
               "DESKMELT_ANDROID_SSD": str(ssd or self.ssd)}
        return subprocess.run([SCRIPT, command], env=env, capture_output=True, text=True, timeout=30)

    def test_makes_the_link_when_the_caches_were_cleared(self):
        # `install` stops after the SSD check: the fake adb lists no emulator.
        for command, message in (("status", f"SSD: {self.ssd}"), ("install", "Start the emulator first")):
            with self.subTest(command):
                result = self.run_script(command)
                self.assertIn(message, result.stdout + result.stderr)
                self.assertEqual(os.readlink(self.link), str(self.ssd))
                self.link.unlink()

    def test_keeps_a_good_link_and_replaces_an_outdated_one(self):
        self.run_script("status")
        self.assertNotIn("Linked", self.run_script("status").stdout)
        self.link.unlink()
        self.link.symlink_to("/nonexistent/DeskMeltAndroid")
        self.assertIn("Linked", self.run_script("status").stdout)
        self.assertEqual(os.readlink(self.link), str(self.ssd))

    def test_never_replaces_a_real_folder(self):
        self.link.mkdir(parents=True)
        (self.link / "kept").touch()
        self.assertEqual(self.run_script("status").returncode, 1)
        self.assertEqual([p.name for p in self.link.iterdir()], ["kept"])

    def test_makes_no_link_without_the_ssd(self):
        result = self.run_script("install", ssd="/nonexistent/DeskMeltAndroid")
        self.assertEqual(result.returncode, 1)
        self.assertIn("Connect it first", result.stderr)
        self.assertFalse(self.link.is_symlink())


if __name__ == "__main__":
    unittest.main()
