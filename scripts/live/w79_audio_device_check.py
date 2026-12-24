#!/usr/bin/env python3
"""W-79 (Windows client): the audio output follows the default output device, and the thread ends when nothing plays.

  python3 -I scripts/live/w79_audio_device_check.py [--client-host operator@windows-pc] [--server local-mac] [--open "🔊"]

Runs in the signed-in desktop of the Windows host (`DesktopTask`). A client of its own (automation arguments, so it does not
join the running client) connects to a Mac server that plays sound, and the script reads what the client wrote into its log
(`%LOCALAPPDATA%\\DeskMelt\\Client\\client.log`):

  1. `audio output started` appears (the sound plays),
  2. the default render device is switched to another one (`IPolicyConfig`): `audio output: the default device changed`
     appears and `audio output started` again; the original default device is ALWAYS put back (finally),
  3. the client's windows are closed (WM_CLOSE) and, after 8 seconds, `audio output: nothing to play, the thread ends` is
     looked for (informational: how the client ends depends on its windows).

The server must be saved in the Windows client (its pairing code is in Credential Manager) and must have sound with a window
whose title matches --open. The running client and server of the host are never stopped. Sound plays on the host's speakers.
Evidence: docs/tests/w79-audio-<host>-<date>/ (client-slice.txt = the log lines of this run, marks.txt).
"""
import argparse
import datetime
import pathlib
import re
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
from testlib import DesktopTask, Run, ps
from testlib.lab import add_device_argument, device_name  # noqa: E402

SCRIPT = r"""param($Out)
$ErrorActionPreference = 'Stop'
trap { ($_ | Out-String) | Set-Content -Encoding utf8 "$Out\error.txt"; 'done' | Set-Content "$Out\done.txt"; break }
function Mark($line) { ('{0:HH:mm:ss.fff} {1}' -f (Get-Date), $line) | Add-Content -Encoding utf8 "$Out\marks.txt" }
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices; using System.Collections.Generic;
[ComImport, Guid("870af99c-171d-4f9e-af0d-e63df40c2bc9")] public class PolicyConfigClient {}
[ComImport, Guid("f8679f50-850a-41cf-9c72-430f290290c8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IPolicyConfig {
  [PreserveSig] int GetMixFormat([MarshalAs(UnmanagedType.LPWStr)] string n, IntPtr f);
  [PreserveSig] int GetDeviceFormat([MarshalAs(UnmanagedType.LPWStr)] string n, bool d, IntPtr f);
  [PreserveSig] int ResetDeviceFormat([MarshalAs(UnmanagedType.LPWStr)] string n);
  [PreserveSig] int SetDeviceFormat([MarshalAs(UnmanagedType.LPWStr)] string n, IntPtr e, IntPtr m);
  [PreserveSig] int GetProcessingPeriod([MarshalAs(UnmanagedType.LPWStr)] string n, bool d, IntPtr a, IntPtr b);
  [PreserveSig] int SetProcessingPeriod([MarshalAs(UnmanagedType.LPWStr)] string n, IntPtr p);
  [PreserveSig] int GetShareMode([MarshalAs(UnmanagedType.LPWStr)] string n, IntPtr m);
  [PreserveSig] int SetShareMode([MarshalAs(UnmanagedType.LPWStr)] string n, IntPtr m);
  [PreserveSig] int GetPropertyValue([MarshalAs(UnmanagedType.LPWStr)] string n, bool f, IntPtr k, IntPtr v);
  [PreserveSig] int SetPropertyValue([MarshalAs(UnmanagedType.LPWStr)] string n, bool f, IntPtr k, IntPtr v);
  [PreserveSig] int SetDefaultEndpoint([MarshalAs(UnmanagedType.LPWStr)] string n, int role);
  [PreserveSig] int SetEndpointVisibility([MarshalAs(UnmanagedType.LPWStr)] string n, bool v);
}
[ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] public class MMDeviceEnumeratorClass {}
[ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IMMDeviceEnumerator {
  [PreserveSig] int EnumAudioEndpoints(int flow, int mask, out IntPtr devices);
  [PreserveSig] int GetDefaultAudioEndpoint(int flow, int role, out IMMDevice device);
}
[ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IMMDevice {
  [PreserveSig] int Activate(ref Guid iid, int ctx, IntPtr p, out IntPtr o);
  [PreserveSig] int OpenPropertyStore(int access, out IntPtr store);
  [PreserveSig] int GetId([MarshalAs(UnmanagedType.LPWStr)] out string id);
}
public static class Dev {
  public static string DefaultRender() {
    var e = (IMMDeviceEnumerator)new MMDeviceEnumeratorClass(); IMMDevice d; string id;
    e.GetDefaultAudioEndpoint(0, 0, out d); d.GetId(out id); return id;
  }
  public static void SetDefault(string id) {
    var p = (IPolicyConfig)new PolicyConfigClient();
    for (int role = 0; role < 3; role++) p.SetDefaultEndpoint(id, role);
  }
}
"@
$log = "$env:LOCALAPPDATA\DeskMelt\Client\client.log"
function LogFrom($offset) {
  $fs = [IO.File]::Open($log, 'Open', 'Read', 'ReadWrite'); try { [void]$fs.Seek($offset, 'Begin')
    (New-Object IO.StreamReader($fs, [Text.Encoding]::UTF8)).ReadToEnd() } finally { $fs.Dispose() }
}
function WaitLog($offset, $pattern, $seconds) {
  for ($i = 0; $i -lt ($seconds * 4); $i++) { if ((LogFrom $offset) -match $pattern) { return $true }; Start-Sleep -Milliseconds 250 }; return $false
}
# The render endpoints that are present, by name (registry), to pick the target of the switch.
$render = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render'
$devices = foreach ($k in Get-ChildItem $render) {
  $state = (Get-ItemProperty $k.PSPath).DeviceState; if ($state -ne 1) { continue }
  $props = Get-ItemProperty "$($k.PSPath)\Properties"
  [pscustomobject]@{ Id = "{0.0.0.00000000}.$($k.PSChildName)"; Name = ($props.'{a45c254e-df1c-4efd-8020-67d146a850e0},2') + ' / ' + ($props.'{b3f8fa53-0004-438e-9003-51a46e139bfc},6') }
}
($devices | ForEach-Object { "$($_.Id) $($_.Name)" }) | Set-Content -Encoding utf8 "$Out\devices.txt"
$original = [Dev]::DefaultRender()
Mark "original-default $original"
$target = ($devices | Where-Object { $_.Id -ne $original -and $_.Name -match '__TARGET__' } | Select-Object -First 1).Id
if (-not $target) { throw 'no target device matching __TARGET__' }
Mark "target $target"
$exe = '__CLIENT__'
$offset = (Get-Item $log).Length
try {
  $client = Start-Process -FilePath $exe -ArgumentList '--host','__SERVER__','--open','__OPEN__','--exit-after','__EXIT__' -PassThru
  Mark "client-started $($client.Id)"
  $started = WaitLog $offset 'audio output started' 45
  Mark "audio-started $started"
  if ($started) {
    Start-Sleep -Seconds 3
    $switchOffset = (Get-Item $log).Length
    Mark 'switch'
    [Dev]::SetDefault($target)
    Mark ("changed-log " + (WaitLog $switchOffset 'the default device changed' 8))
    Start-Sleep -Seconds 3
    Mark ("restarted-log " + ((LogFrom $switchOffset) -match 'audio output started'))
  }
} finally {
  [Dev]::SetDefault($original)
  Mark ("restored-default " + ([Dev]::DefaultRender() -eq $original))
}
if ($started) {
  $closeOffset = (Get-Item $log).Length
  Mark ("client-alive " + (-not $client.HasExited))
  $titles = (Get-Process -Id $client.Id -ErrorAction SilentlyContinue).MainWindowTitle
  Mark "main-window-title '$titles'"
  Add-Type -Namespace W -Name U -MemberDefinition '[DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc p, IntPtr l); public delegate bool EnumProc(IntPtr h, IntPtr l); [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid); [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h); [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);'
  $handles = New-Object System.Collections.Generic.List[IntPtr]
  [W.U]::EnumWindows({ param($h, $l) $p = 0; [void][W.U]::GetWindowThreadProcessId($h, [ref]$p); if ($p -eq $client.Id -and [W.U]::IsWindowVisible($h)) { $handles.Add($h) }; $true }, [IntPtr]::Zero) | Out-Null
  Mark "visible-windows $($handles.Count)"
  foreach ($h in $handles) { [void][W.U]::PostMessage($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) }   # WM_CLOSE
  Mark ("thread-ended-log " + (WaitLog $closeOffset 'nothing to play' 12))
  Start-Sleep -Seconds 1
  Mark ("client-alive-after-close " + (-not $client.HasExited))
}
(LogFrom $offset) | Set-Content -Encoding utf8 "$Out\client-slice.txt"
if ($client -and -not $client.HasExited) { [void]$client.WaitForExit(2000); if (-not $client.HasExited) { Stop-Process -Id $client.Id -Force } }
'done' | Set-Content "$Out\done.txt"
"""


def pids(host, name):
    return ps(host, f"(Get-Process {name} -ErrorAction SilentlyContinue | Sort-Object Id | ForEach-Object {{ $_.Id }}) -join ','",
              check=False).strip()


def main():
    ap = argparse.ArgumentParser()
    add_device_argument(ap, "--client-host", "windows-pc", "ssh")
    add_device_argument(ap, "--client-path", "windows-pc", "client_path")
    ap.add_argument("--server", type=device_name, default=device_name("local-mac"), help="a server saved in the Windows client (host name as saved)")
    ap.add_argument("--open", default="🔊", help="text in the title or app name of a window that plays sound")
    ap.add_argument("--target", default="Steam Streaming Speakers", help="name (regex) of the output device to switch to")
    ap.add_argument("--exit-after", type=int, default=100)
    args = ap.parse_args()
    name = args.client_host.split("@")[-1]
    with Run(f"w79-audio-{name}", date=datetime.date.today().strftime("%Y%m%d")) as t:
        d = pathlib.Path(t.dir)
        for stale in ("marks.txt", "error.txt", "done.txt", "client-slice.txt", "devices.txt"):
            (d / stale).unlink(missing_ok=True)
        clients_before, servers_before = pids(args.client_host, "deskmelt"), pids(args.client_host, "deskmelt-server")
        t.note("client/server PIDs before", f"{clients_before} / {servers_before}")
        script = (SCRIPT.replace("__CLIENT__", args.client_path).replace("__SERVER__", args.server).replace("__OPEN__", args.open)
                  .replace("__EXIT__", str(args.exit_after)).replace("__TARGET__", args.target))
        with DesktopTask(args.client_host, script, log=t.log, time_limit_minutes=4) as task:
            task.start()
            finished = task.wait("done.txt", args.exit_after + 60)
            t.check("desktop task finished", finished)
            if finished:
                task.fetch(t.dir)
        if (d / "error.txt").exists():
            t.note("script error", (d / "error.txt").read_text(encoding="utf-8-sig")[:800])
            t.check("the script ran without an error", False)
        marks = (d / "marks.txt").read_text(encoding="utf-8-sig") if (d / "marks.txt").exists() else ""
        t.note("marks", marks.replace("\r", "").strip().replace("\n", " // "))

        def flag(key):
            m = re.search(rf"{key} (\w+)", marks)
            return bool(m) and m.group(1) == "True"

        t.check("the sound started playing (`audio output started`)", flag("audio-started"))
        t.check("the switch of the default device was logged (`the default device changed`)", flag("changed-log"))
        t.check("the output started again on the new device", flag("restarted-log"))
        t.check("the original default device is back", flag("restored-default"))
        t.note("thread ended after the windows were closed (informational)", "yes" if flag("thread-ended-log") else "no")
        clients_after, servers_after = pids(args.client_host, "deskmelt"), pids(args.client_host, "deskmelt-server")
        t.check("the original client and server PIDs are still there",
                set(clients_before.split(",")) <= set(clients_after.split(",")) and servers_before == servers_after)


if __name__ == "__main__":
    main()
