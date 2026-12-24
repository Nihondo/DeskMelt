import importlib.util
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

module_path = Path(__file__).resolve().parents[1] / "macos_smoke_credentials.py"
spec = importlib.util.spec_from_file_location("macos_smoke_credentials", module_path)
credentials = importlib.util.module_from_spec(spec)
spec.loader.exec_module(credentials)


class CredentialTests(unittest.TestCase):
    def test_first_run_creates_and_second_run_reuses_the_same_item(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(credentials, "security") as security:
            directory = Path(tmp)
            security.side_effect = [subprocess.CompletedProcess([], 0, "", ""),
                                    subprocess.CompletedProcess([], 0, "abc123\n", "")]
            with patch.object(credentials.secrets, "token_hex", return_value="abc123"):
                first = credentials.pairing_for(directory, "/test/Server.app")
            second = credentials.pairing_for(directory, "/test/Server.app")
            self.assertEqual(first, second)
            self.assertEqual(security.call_count, 2)
            self.assertEqual(security.call_args_list[0].args[0], "add-generic-password")
            self.assertEqual(security.call_args_list[1].args[0], "find-generic-password")
            self.assertNotIn("abc123", (directory / "credentials.json").read_text())
            self.assertEqual((directory / "credentials.json").stat().st_mode & 0o777, 0o600)

    def test_missing_or_unreadable_item_is_never_replaced(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(credentials, "security") as security:
            directory = Path(tmp)
            security.return_value = subprocess.CompletedProcess([], 0, "", "")
            credentials.pairing_for(directory, "/test/Server.app")
            security.reset_mock()
            security.return_value = subprocess.CompletedProcess([], 44, "", "not found")
            with self.assertRaisesRegex(RuntimeError, "was not replaced"):
                credentials.pairing_for(directory, "/test/Server.app")
            security.assert_called_once()
            self.assertEqual(security.call_args.args[0], "find-generic-password")

    def test_foreign_server_and_symlink_metadata_are_rejected(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(credentials, "security") as security:
            directory = Path(tmp)
            security.return_value = subprocess.CompletedProcess([], 0, "", "")
            credentials.pairing_for(directory, "/test/Server.app")
            security.reset_mock()
            with self.assertRaisesRegex(RuntimeError, "different server"):
                credentials.pairing_for(directory, "/test/Other.app")
            security.assert_not_called()
            (directory / "credentials.json").unlink()
            (directory / "credentials.json").symlink_to("/dev/null")
            with self.assertRaises(OSError):
                credentials.pairing_for(directory, "/test/Server.app")

    def test_running_dedicated_server_blocks_a_new_run(self):
        instance = credentials.PREFIX + "A6CEBC19-DC05-4745-900E-1E24D77F6D19"
        command = f"/test/Server.app/Contents/MacOS/DeskMeltServer --instance {instance} --port 1234\n"
        with patch.object(credentials.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, command, "")):
            with self.assertRaisesRegex(RuntimeError, "still running"):
                credentials.ensure_instance_stopped("/test/Server.app", instance)
            credentials.ensure_instance_stopped("/test/Server.app", instance + "-other")

    def test_forget_deletes_only_the_registered_test_item(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(credentials, "security") as security, \
                patch.object(credentials, "ensure_instance_stopped"):
            directory = Path(tmp)
            security.return_value = subprocess.CompletedProcess([], 0, "", "")
            instance, _ = credentials.pairing_for(directory, "/test/Server.app")
            security.reset_mock()
            credentials.forget_pairing(directory, "/test/Server.app")
            security.assert_called_once_with("delete-generic-password", "-s", credentials.SERVICE, "-a", instance)
            self.assertFalse((directory / "credentials.json").exists())

    def test_forget_keeps_metadata_if_keychain_deletion_fails(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(credentials, "security") as security, \
                patch.object(credentials, "ensure_instance_stopped"):
            directory = Path(tmp)
            security.return_value = subprocess.CompletedProcess([], 0, "", "")
            credentials.pairing_for(directory, "/test/Server.app")
            security.return_value = subprocess.CompletedProcess([], 1, "", "error")
            with self.assertRaisesRegex(RuntimeError, "metadata was retained"):
                credentials.forget_pairing(directory, "/test/Server.app")
            self.assertTrue((directory / "credentials.json").exists())

    def test_failed_creation_retains_account_metadata(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(credentials, "security") as security:
            directory = Path(tmp)
            security.return_value = subprocess.CompletedProcess([], 1, "", "error")
            with self.assertRaisesRegex(RuntimeError, "metadata was retained"):
                credentials.pairing_for(directory, "/test/Server.app")
            metadata = json.loads((directory / "credentials.json").read_text())
            self.assertTrue(metadata["instance"].startswith(credentials.PREFIX))
            security.assert_called_once()


if __name__ == "__main__":
    unittest.main()
