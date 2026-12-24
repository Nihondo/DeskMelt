"""Command helpers: local commands, ssh to Mac/Windows hosts, small utilities."""
import base64
import shlex
import socket
import subprocess
import time
from types import SimpleNamespace


def q(value):
    return shlex.quote(str(value))


def run(argv, timeout=60, log=None, check=False, input=None, env=None):
    """Run a local command. Output is returned (not printed); `log(msg)` receives command and output.

    Returns SimpleNamespace(rc, out, err). With check=True a non-zero exit raises RuntimeError."""
    if log:
        log("$ " + (argv if isinstance(argv, str) else shlex.join(argv)))
    try:
        p = subprocess.run(argv, shell=isinstance(argv, str), capture_output=True, text=True,
                           timeout=timeout, input=input, env=env)
    except subprocess.TimeoutExpired as e:
        if log:
            log(f"[timeout after {timeout}s]")
        raise RuntimeError(f"timeout after {timeout}s: {argv}") from e
    if log:
        if p.stdout:
            log(p.stdout.rstrip())
        if p.stderr:
            log("[stderr] " + p.stderr.rstrip())
        log(f"[rc {p.returncode}]")
    if check and p.returncode != 0:
        raise RuntimeError(f"rc {p.returncode}: {argv}: {(p.stderr or p.stdout).strip()[-300:]}")
    return SimpleNamespace(rc=p.returncode, out=p.stdout.strip(), err=p.stderr.strip())


def ssh(host, command, timeout=60, log=None, check=True):
    """Run `command` on `host` with batch-mode ssh (existing known_hosts, no prompts). Returns stdout."""
    r = run(["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=8", host, command],
            timeout=timeout, log=log, check=check)
    return r.out


def ps(host, script, timeout=60, log=None, check=True):
    """Run a PowerShell script on a Windows host through ssh without quoting problems (-EncodedCommand).

    This is SSH session 0: use it for reading state and file work, not for GUI, capture or input."""
    prelude = "$ProgressPreference='SilentlyContinue';[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false);"
    encoded = base64.b64encode((prelude + script).encode("utf-16-le")).decode("ascii")
    return ssh(host, f"powershell.exe -NoProfile -NonInteractive -EncodedCommand {encoded}",
               timeout=timeout, log=log, check=check)


def local_port():
    """A free loopback port (race-prone by nature: use it right away)."""
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def wait_until(predicate, timeout=10.0, interval=0.2, what="condition"):
    """Poll until predicate() is truthy; returns its value. Raises TimeoutError with `what` otherwise."""
    end = time.monotonic() + timeout
    while True:
        value = predicate()
        if value:
            return value
        if time.monotonic() >= end:
            raise TimeoutError(f"{what} not met within {timeout}s")
        time.sleep(interval)
