import importlib.util
import pathlib
import sys
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
spec = importlib.util.spec_from_file_location("hid_keys_check", ROOT / "scripts/live/hid_keys_check.py")
hid_keys_check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(hid_keys_check)


class HidKeysCheckTests(unittest.TestCase):
    def test_tis_states_dedupes_and_names(self):
        log = "     54 com.apple.keylayout.ABC\n   3233 com.apple.inputmethod.Kotoeri.RomajiTyping.Japanese\n" \
              "   4000 com.apple.inputmethod.Kotoeri.RomajiTyping.Japanese\n   4905 com.apple.keylayout.ABC\n  30008 end\n"
        self.assertEqual(hid_keys_check.tis_states(log), ["ABC", "Japanese", "ABC"])

    def test_tis_states_ignores_noise(self):
        self.assertEqual(hid_keys_check.tis_states("\n garbage line here\n"), [])

    def test_ime_plan_per_target(self):
        keys, expected = hid_keys_check.ime_plan("android-tablet")
        self.assertEqual(expected, ["Japanese", "ABC", "Japanese", "ABC"])
        self.assertNotIn("hankaku", keys)
        keys, expected = hid_keys_check.ime_plan("ipad")
        self.assertEqual(expected[-2:], ["Japanese", "ABC"])
        keys, expected = hid_keys_check.ime_plan("windows-pc")
        self.assertIn(("double", "hankaku", 0.3), keys)
        self.assertEqual(len(expected), 8)
        self.assertEqual(expected[-1], "ABC")


if __name__ == "__main__":
    unittest.main()
