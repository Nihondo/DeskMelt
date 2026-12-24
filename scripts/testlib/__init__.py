"""Shared helpers for scripted DeskMelt tests (see README.md).

    from testlib import Run, Ledger, Preserve, McpClient, CometKeyboard, ssh, ps
"""
from .shell import run, ssh, ps, q, local_port, wait_until
from .report import Run, exit_with
from .owned import Ledger, Preserve, unix_pids, windows_pids
from .mcp import McpClient, McpError, Result
from .windesk import DesktopTask
from .hidkbd import CometError, CometKeyboard, TargetMismatch, UnsupportedKey
from .keyprobe import KeyProbe, MacKeyProbe, ProbeError, WinKeyProbe
from .rawclient import RawClient

__all__ = ["run", "ssh", "ps", "q", "local_port", "wait_until", "Run", "exit_with", "Ledger", "Preserve",
           "unix_pids", "windows_pids", "McpClient", "McpError", "Result", "DesktopTask", "CometKeyboard", "CometError", "TargetMismatch",
           "UnsupportedKey", "KeyProbe", "MacKeyProbe", "WinKeyProbe", "ProbeError", "RawClient"]
