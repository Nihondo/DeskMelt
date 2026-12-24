#!/usr/bin/env python3
"""Serialize desktop smoke runs and keep their isolated pairing code in Keychain."""

import fcntl
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import uuid

SERVICE = "com.dmng.deskmelt.DeskMeltServer.pairingCode"
PREFIX = "smoke-autotest-"


def security(*args):
    return subprocess.run(["/usr/bin/security", *args], capture_output=True, text=True, check=False)


def read_metadata(path, server):
    # Reject links, unexpectedly shared files, and corrupt or foreign metadata.
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
    with os.fdopen(fd, "r", encoding="utf-8") as stream:
        metadata = json.load(stream)
        info = os.fstat(stream.fileno())
    if info.st_uid != os.getuid() or info.st_mode & 0o077:
        raise RuntimeError("Smoke-test metadata must be private and owned by the current user")
    if not isinstance(metadata, dict):
        raise RuntimeError("Invalid smoke-test metadata")
    instance = metadata.get("instance", "")
    if not instance.startswith(PREFIX):
        raise RuntimeError("Invalid smoke-test account")
    uuid.UUID(instance[len(PREFIX):])
    if metadata.get("server") != server:
        raise RuntimeError("Smoke-test credentials belong to a different server app path")
    return metadata


def save_metadata(path, metadata):
    # Preserve the account before creating an item, so an interrupted setup can recover it.
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as stream:
        json.dump(metadata, stream)
        stream.flush()
        os.fsync(stream.fileno())


def pairing_for(directory, server):
    path = directory / "credentials.json"
    if path.exists() or path.is_symlink():
        metadata = read_metadata(path, server)
        result = security("find-generic-password", "-s", SERVICE, "-a", metadata["instance"], "-w")
        if result.returncode:
            raise RuntimeError("Cannot read the existing smoke-test Keychain item; it was not replaced")
        pairing = result.stdout.rstrip("\n")
        if not pairing:
            raise RuntimeError("The existing smoke-test Keychain item is empty")
        return metadata["instance"], pairing

    metadata = {"instance": PREFIX + str(uuid.uuid4()).upper(), "server": server}
    save_metadata(path, metadata)
    pairing = secrets.token_hex(16)
    result = security("add-generic-password", "-s", SERVICE, "-a", metadata["instance"], "-T", server, "-w", pairing)
    if result.returncode:
        # If interrupted, retain metadata and never overwrite an unknown item on the next run.
        raise RuntimeError("Could not create the smoke-test Keychain item; metadata was retained for recovery")
    print("Created a dedicated smoke-test Keychain item; the server may ask for one-time access.", flush=True)
    return metadata["instance"], pairing


def forget_pairing(directory, server):
    path = directory / "credentials.json"
    if not path.exists() and not path.is_symlink():
        print("No smoke-test Keychain item is registered.")
        return
    metadata = read_metadata(path, server)
    ensure_instance_stopped(server, metadata["instance"])
    result = security("delete-generic-password", "-s", SERVICE, "-a", metadata["instance"])
    if result.returncode:
        raise RuntimeError("Could not remove the smoke-test Keychain item; metadata was retained")
    path.unlink()
    print("Removed the dedicated smoke-test Keychain item.")


def ensure_instance_stopped(server, instance):
    result = subprocess.run(["/bin/ps", "-axo", "command="], capture_output=True, text=True, check=True)
    executable = server + "/Contents/MacOS/DeskMeltServer"
    for command in result.stdout.splitlines():
        if command.startswith(executable + " ") and ("--instance " + instance) in command:
            raise RuntimeError("The smoke-test server instance is still running; stop it before retrying")


def main():
    if len(sys.argv) not in (3, 4) or (len(sys.argv) == 4 and sys.argv[3] != "--forget-credentials"):
        raise RuntimeError("Usage: macos_smoke_credentials.py SCRIPT SERVER_APP [--forget-credentials]")
    script, server = sys.argv[1:3]
    should_forget = len(sys.argv) == 4
    server = os.path.realpath(server)
    directory = Path.home() / "Library" / "Application Support" / "DeskMelt" / "DesktopSmoke"
    directory.mkdir(mode=0o700, parents=True, exist_ok=True)
    info = directory.lstat()
    if directory.is_symlink() or info.st_uid != os.getuid() or info.st_mode & 0o077:
        raise RuntimeError("Smoke-test directory must be private, owned by the current user, and not a link")
    fd = os.open(directory / "run.lock", os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, "a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise RuntimeError("A desktop smoke test is already running") from None
        if should_forget:
            forget_pairing(directory, server)
            return 0
        instance, pairing = pairing_for(directory, server)
        ensure_instance_stopped(server, instance)
        env = os.environ.copy()
        env.update(DESKMELT_SMOKE_MANAGED="1", DESKMELT_SMOKE_INSTANCE=instance,
                   DESKMELT_SMOKE_PAIRING=pairing, DESKMELT_SMOKE_SERVER=server)
        return subprocess.run([script], env=env, check=False).returncode


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        print(f"Desktop smoke setup failed: {error}", file=sys.stderr)
        sys.exit(1)
