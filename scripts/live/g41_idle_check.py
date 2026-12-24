#!/usr/bin/env python3
"""G-41 on a Windows server: does "Keep Screen Unlocked" (or a connected client) keep the screen saver from starting?

Uses a one-minute Blank screen saver (not secure: no password on resume, so no sign-in is needed) as the visible
sign of the idle path that would lock the screen. Four conditions, each observed for ~100 s without any input on the
machine (the user must keep hands off it):

  S1 setting off, no client      -> the saver starts after ~60 s (baseline)
  S2 setting on (the open settings window's check box, BM_CLICK), no client -> it does not start
  S3 setting off, an MCP client connected                                   -> it does not start
  S4 the client gone again, setting off                                     -> it starts again

The screen saver settings and the server setting are restored at the end (also on failure). Needs the server's settings
window open (it is found by its class `DeskMeltSettings`; the check box by its Japanese or English title).

  python3 -I scripts/live/g41_idle_check.py --host operator@windows-vm --config <private mcp config for that server> --server windows-vm

The MCP config names the server, e.g. {"servers":[{"name":"windows-vm","host":"windows-vm.example","port":47800,
"code":{"keychain":true},"allow":{"apps":["deskmelt-server.exe","explorer.exe"]}}]}.
"""
import argparse
import datetime
import json
import pathlib
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
from testlib import DesktopTask, Ledger, McpClient, Preserve, Run, ps, windows_pids  # noqa: E402
from testlib.lab import device_name  # noqa: E402

TYPES = r"""
Add-Type -TypeDefinition @'
using System;using System.Text;using System.Runtime.InteropServices;
public class DmG41 {
 [StructLayout(LayoutKind.Sequential)] public struct LASTINPUTINFO{public uint cbSize;public uint dwTime;}
 public delegate bool EP(IntPtr h,IntPtr l);
 [DllImport("user32.dll")] public static extern bool GetLastInputInfo(ref LASTINPUTINFO p);
 [DllImport("user32.dll")] public static extern bool SystemParametersInfo(uint a,uint b,ref int c,uint d);
 [DllImport("user32.dll")] public static extern bool SystemParametersInfo(uint a,uint b,IntPtr c,uint d);
 [DllImport("kernel32.dll")] public static extern uint GetTickCount();
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c,string t);
 [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr h,EP p,IntPtr l);
 [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")] public static extern int GetClassName(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")] public static extern void mouse_event(uint f,int dx,int dy,uint d,UIntPtr e);
 [DllImport("user32.dll")] public static extern void keybd_event(byte v,byte s,uint f,UIntPtr e);
 public static uint IdleMs(){ var i=new LASTINPUTINFO(); i.cbSize=8; GetLastInputInfo(ref i); return GetTickCount()-i.dwTime; }
 public static bool SaverRunning(){ int v=0; SystemParametersInfo(0x72,0,ref v,0); return v!=0; }
 public static int GetInt(uint a){ int v=0; SystemParametersInfo(a,0,ref v,0); return v; }
 public static void SetSaver(int active,int timeout){ SystemParametersInfo(0x0011,(uint)active,IntPtr.Zero,3); SystemParametersInfo(0x000F,(uint)timeout,IntPtr.Zero,3); }
 public static void Poke(){ keybd_event(0x10,0,0,UIntPtr.Zero); keybd_event(0x10,0,2,UIntPtr.Zero); }
 public static IntPtr FindCheckBox(){
  IntPtr w=FindWindow("DeskMeltSettings",null); if(w==IntPtr.Zero) return IntPtr.Zero; IntPtr found=IntPtr.Zero;
  EnumChildWindows(w,(h,l)=>{ var c=new StringBuilder(32); GetClassName(h,c,32); var t=new StringBuilder(128); GetWindowText(h,t,128);
    if(c.ToString()=="Button" && (t.ToString().Contains("画面のロックを防ぐ")||t.ToString().Contains("Keep Screen Unlocked"))){ found=h; return false;} return true;},IntPtr.Zero);
  return found; }
}
'@
"""

SAVER_SET = r"""param($Out)
""" + TYPES + r"""
$backup=@{ active=[DmG41]::GetInt(0x0010); timeout=[DmG41]::GetInt(0x000E) }
$d=Get-ItemProperty 'HKCU:\Control Panel\Desktop'
$backup.regTimeout=$d.ScreenSaveTimeOut; $backup.regScr=$d.'SCRNSAVE.EXE'; $backup.regSecure=$d.ScreenSaverIsSecure; $backup.regActive=$d.ScreenSaveActive
$backup|ConvertTo-Json|Set-Content (Join-Path $env:LOCALAPPDATA 'dm-g41-saver-backup.json')
Set-ItemProperty 'HKCU:\Control Panel\Desktop' -Name 'SCRNSAVE.EXE' -Value 'C:\Windows\System32\scrnsave.scr'
Set-ItemProperty 'HKCU:\Control Panel\Desktop' -Name 'ScreenSaverIsSecure' -Value '0'
Set-ItemProperty 'HKCU:\Control Panel\Desktop' -Name 'ScreenSaveTimeOut' -Value '60'
[DmG41]::SetSaver(1,60)
$backup|ConvertTo-Json -Compress|Set-Content (Join-Path $Out 'backup.json')
'ok'|Set-Content (Join-Path $Out 'done.txt')
"""

SAVER_RESTORE = r"""param($Out)
""" + TYPES + r"""
$f=Join-Path $env:LOCALAPPDATA 'dm-g41-saver-backup.json'
if(Test-Path $f){
  $b=Get-Content $f -Raw | ConvertFrom-Json
  foreach($n in 'ScreenSaveTimeOut','SCRNSAVE.EXE','ScreenSaverIsSecure'){ Remove-ItemProperty 'HKCU:\Control Panel\Desktop' -Name $n -EA SilentlyContinue }
  if($b.regTimeout){ Set-ItemProperty 'HKCU:\Control Panel\Desktop' -Name 'ScreenSaveTimeOut' -Value ([string]$b.regTimeout) }
  if($b.regScr){ Set-ItemProperty 'HKCU:\Control Panel\Desktop' -Name 'SCRNSAVE.EXE' -Value ([string]$b.regScr) }
  if($b.regSecure){ Set-ItemProperty 'HKCU:\Control Panel\Desktop' -Name 'ScreenSaverIsSecure' -Value ([string]$b.regSecure) }
  # No SPI_SET here: SPI_GETSCREENSAVEACTIVE/TIMEOUT report 0 when no saver is configured and writing that back changes
  # the registry (ScreenSaveActive 1 -> 0, ScreenSaveTimeOut 0 added). The values above restore it exactly.
  if($null -ne $b.regActive){ Set-ItemProperty 'HKCU:\Control Panel\Desktop' -Name 'ScreenSaveActive' -Value ([string]$b.regActive) }
  Remove-Item $f -EA SilentlyContinue
}
if([DmG41]::SaverRunning()){ Get-Process -Name 'scrnsave.scr' -EA SilentlyContinue | Where-Object { $_.Path -eq 'C:\Windows\System32\scrnsave.scr' } | Stop-Process -Force; Start-Sleep -Seconds 1; [DmG41]::Poke() }
$d=Get-ItemProperty 'HKCU:\Control Panel\Desktop'
"restored: active=$($d.ScreenSaveActive) timeout=[$($d.ScreenSaveTimeOut)] scr=[$($d.'SCRNSAVE.EXE')] secure=[$($d.ScreenSaverIsSecure)] spiTimeout=$([DmG41]::GetInt(0x000E)) saverRunning=$([DmG41]::SaverRunning())"|Set-Content (Join-Path $Out 'restored.txt')
'ok'|Set-Content (Join-Path $Out 'done.txt')
"""

TOGGLE = r"""param($Out)
""" + TYPES + r"""
$cb=[DmG41]::FindCheckBox()
if($cb -eq [IntPtr]::Zero){ 'error: settings window or check box not found'|Set-Content (Join-Path $Out 'toggle.txt'); 'x'|Set-Content (Join-Path $Out 'done.txt'); exit }
$want=@WANT@
$before=[int][DmG41]::SendMessage($cb,0xF0,[IntPtr]::Zero,[IntPtr]::Zero)
if($before -ne $want){ [void][DmG41]::SendMessage($cb,0xF5,[IntPtr]::Zero,[IntPtr]::Zero); Start-Sleep -Milliseconds 1500 }
$after=[int][DmG41]::SendMessage($cb,0xF0,[IntPtr]::Zero,[IntPtr]::Zero)
$json=(Get-Content (Join-Path $env:APPDATA 'DeskMelt\default\settings.json') -Raw | ConvertFrom-Json)
"before=$before after=$after saved_keepsScreenUnlocked=$($json.keepsScreenUnlocked)"|Set-Content (Join-Path $Out 'toggle.txt')
'ok'|Set-Content (Join-Path $Out 'done.txt')
"""

OBSERVE = r"""param($Out)
""" + TYPES + r"""
$seconds=@SECONDS@
# A clean start: end a saver left over from the previous condition (the saver of this test: the process is named `scrnsave.scr`, with the extension) and reset the idle time
# with a key press (a synthetic 1 px mouse move neither ends the saver nor resets the idle time).
if([DmG41]::SaverRunning()){ Get-Process -Name 'scrnsave.scr' -EA SilentlyContinue | Where-Object { $_.Path -eq 'C:\Windows\System32\scrnsave.scr' } | Stop-Process -Force; Start-Sleep -Seconds 1 }
[DmG41]::Poke(); Start-Sleep -Milliseconds 800
$idleAtStart=[DmG41]::IdleMs()
$start=Get-Date; $first=$null; $max=0; $samples=@()
while(((Get-Date)-$start).TotalSeconds -lt $seconds){
  $idle=[DmG41]::IdleMs(); if($idle -gt $max){$max=$idle}
  $run=[DmG41]::SaverRunning(); $t=[int]((Get-Date)-$start).TotalSeconds
  if($t % 10 -eq 0 -and -not ($samples | Where-Object {$_ -like "t=$t *"})){ $samples+="t=$t idleMs=$idle saver=$run" }
  if($run){ $first=[int]((Get-Date)-$start).TotalSeconds; break }
  Start-Sleep -Milliseconds 500
}
$wasRunning=[DmG41]::SaverRunning()
if($wasRunning){ Get-Process -Name 'scrnsave.scr' -EA SilentlyContinue | Where-Object { $_.Path -eq 'C:\Windows\System32\scrnsave.scr' } | Stop-Process -Force; Start-Sleep -Seconds 1; [DmG41]::Poke(); Start-Sleep -Seconds 1 }
@{ idleMsAtStart=$idleAtStart; saverStartedAtSeconds=$first; maxIdleMs=$max; samples=$samples; saverRunningAfterWake=[DmG41]::SaverRunning() }|ConvertTo-Json -Compress|Set-Content (Join-Path $Out 'observe.json')
'ok'|Set-Content (Join-Path $Out 'done.txt')
"""


def run_desktop(host, script, log, fetch, timeout=60, minutes=4):
    with DesktopTask(host, script, log=log, time_limit_minutes=minutes) as task:
        task.start()
        ok = task.wait("done.txt", timeout)
        d = pathlib.Path(tempfile.mkdtemp())
        task.fetch(d)
        path = d / fetch
        return ok, (path.read_text(encoding="utf-8-sig").strip() if path.exists() else "")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--host", required=True, help="user@host of the Windows machine (SSH)")
    ap.add_argument("--config", required=True, help="private MCP config naming --server")
    ap.add_argument("--server", type=device_name, required=True)
    ap.add_argument("--seconds", type=int, default=100)
    ap.add_argument("--port", type=int, default=47800)
    args = ap.parse_args()
    host = args.host
    with Run(f"g41-idle-{args.server}", date=datetime.date.today().strftime("%Y%m%d")) as t, Ledger(log=t.log) as owned:
        keep = Preserve(lambda: windows_pids(host, ["deskmelt-server"]), log=t.log)

        def toggle(want):
            ok, text = run_desktop(host, TOGGLE.replace("@WANT@", str(want)), t.log, "toggle.txt", 40)
            t.note(f"toggle_{want}", text)
            return ok and text.endswith(f"after={want} saved_keepsScreenUnlocked={'True' if want else 'False'}"), text

        def observe(name):
            ok, text = run_desktop(host, OBSERVE.replace("@SECONDS@", str(args.seconds)), t.log, "observe.json",
                                   args.seconds + 60, minutes=5)
            data = json.loads(text) if text else {}
            t.note(name, data)
            return data

        t.phase("precondition: no authenticated client (any connection keeps the screen awake, setting or not)")
        count = ps(host, "@(Get-NetTCPConnection -LocalPort " + str(args.port) + " -State Established -EA SilentlyContinue).Count", log=t.log).strip()
        peers = ps(host, "(Get-NetTCPConnection -LocalPort " + str(args.port) + " -State Established -EA SilentlyContinue | ForEach-Object RemoteAddress) -join ','", log=t.log).strip()
        t.note("established_connections_at_start", {"count": count, "peers": peers})
        t.check("no client is connected at the start (S1/S2/S4 need that; quit the DeskMelt clients that keep a connection)", count == "0", f"{count} connection(s) from {peers}")
        if count != "0":
            return
        t.phase("make sure the setting is off, then set a 60 s Blank screen saver")
        ok, text = toggle(0)
        t.check("setting is off at the start", ok, text)
        owned.add("server setting off", lambda: toggle(0))
        ok, text = run_desktop(host, SAVER_SET, t.log, "backup.json", 40)
        t.check("screen saver set", ok, text)
        owned.add("screen saver settings", lambda: run_desktop(host, SAVER_RESTORE, t.log, "restored.txt", 40))

        t.phase("S1: setting off, no client -> the saver starts (baseline)")
        s1 = observe("S1")
        started = s1.get("saverStartedAtSeconds")
        t.check("S1 saver started (baseline)", started is not None and 40 <= started <= args.seconds, str(s1))

        t.phase("S2: setting on, no client -> no saver")
        ok, text = toggle(1)
        t.check("setting switched on (saved)", ok, text)
        s2 = observe("S2")
        t.check("S2 saver did not start", s2.get("saverStartedAtSeconds") is None, str(s2))
        ok, text = toggle(0)
        t.check("setting switched off again", ok, text)

        t.phase("S3: setting off, MCP client connected -> no saver")
        with McpClient.installed(config=args.config, timeout=60) as mcp:
            mcp.call("servers")
            mcp.call("windows", server=args.server).require_ok()
            s3 = observe("S3")
            t.check("S3 saver did not start", s3.get("saverStartedAtSeconds") is None, str(s3))
        t.phase("S4: the client is gone, setting off -> the saver starts again")
        s4 = observe("S4")
        t.check("S4 saver started again", s4.get("saverStartedAtSeconds") is not None, str(s4))

        t.phase("verify")
        same, before, after = keep.verify()
        t.check("server PID unchanged", same, f"{before} -> {after}")
    sys.exit(1 if t.failed or owned.errors else 0)


if __name__ == "__main__":
    main()
