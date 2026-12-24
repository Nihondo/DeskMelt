# Derived from docs/tests/ime-winclient-20261122/ime_raw_hook.ps1: logs EVERY key (Raw Input + WH_KEYBOARD_LL) by identity.
param($Out)
# Phase 0-1b, second part: does the keyboard send the physical release (RI_KEY_BREAK) of 半角/全角, ひらがな and 英数?
# Raw Input (WM_INPUT, what the keyboard reports before the layout and the IME) and a low-level hook (what the Windows client
# sees) are logged on ONE clock, only for these keys (scan 0x29 / 0x3A / 0x70 / 0x73 / 0x79 / 0x7B / 0x7D, and the virtual keys
# 0x15 0x16 0x19 0x1C 0x1D 0x1A 0xF0-0xF5 where there is no scan code); never what is typed.
$ErrorActionPreference = 'Stop'
$log = Join-Path $Out 'keys.log'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -ReferencedAssemblies System.Windows.Forms -TypeDefinition @'
using System;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Windows.Forms;
public static class KeyLogs {
  public static string Path; public static Stopwatch Clock = Stopwatch.StartNew(); public static int Count; public static int WmInput; public static string Error = "";
  static bool Interesting(uint vk, uint scan) { return true; }   // matrix run: every key (the original kept only the Japanese keys)
  public static void Write(string line) { File.AppendAllText(Path, line + "\n"); Count++; }

  // ---- low-level hook ----
  delegate IntPtr Proc(int code, IntPtr w, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] struct KBDLL { public uint vk; public uint scan; public uint flags; public uint time; public IntPtr extra; }
  [DllImport("user32.dll")] static extern IntPtr SetWindowsHookEx(int id, Proc p, IntPtr mod, uint tid);
  [DllImport("user32.dll")] static extern bool UnhookWindowsHookEx(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr CallNextHookEx(IntPtr h, int code, IntPtr w, IntPtr l);
  [DllImport("kernel32.dll")] static extern IntPtr GetModuleHandle(string n);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern IntPtr GetKeyboardLayout(uint thread);
  static Proc keep; static IntPtr hook;
  static IntPtr Cb(int code, IntPtr w, IntPtr l) {
    if (code >= 0) {
      KBDLL k = (KBDLL)Marshal.PtrToStructure(l, typeof(KBDLL));
      if (Interesting(k.vk, k.scan)) {
        uint pid; uint tid = GetWindowThreadProcessId(GetForegroundWindow(), out pid);
        string msg = ((int)w == 0x100) ? "DOWN" : ((int)w == 0x101) ? "UP  " : ((int)w == 0x104) ? "SDWN" : ((int)w == 0x105) ? "SUP " : ((int)w).ToString("X");
        Write(string.Format("{0,8} LL  {1} vk=0x{2:X2} scan=0x{3:X2} hkl={4:X} flags=0x{5:X2}", Clock.ElapsedMilliseconds, msg, k.vk, k.scan, GetKeyboardLayout(tid).ToInt64(), k.flags));
      }
    }
    return CallNextHookEx(hook, code, w, l);
  }
  public static void InstallHook() { keep = Cb; hook = SetWindowsHookEx(13, keep, GetModuleHandle(null), 0); if (hook == IntPtr.Zero) throw new Exception("SetWindowsHookEx failed"); }
  public static void RemoveHook() { UnhookWindowsHookEx(hook); }

  // ---- self test: F13 (scan 0x64), a key no application uses, sent through SendInput ----
  [StructLayout(LayoutKind.Sequential)] struct MOUSEINPUT { public int dx; public int dy; public uint mouseData; public uint dwFlags; public uint time; public IntPtr dwExtraInfo; }
  [StructLayout(LayoutKind.Sequential)] struct KEYBDINPUT { public ushort wVk; public ushort wScan; public uint dwFlags; public uint time; public IntPtr dwExtraInfo; }
  [StructLayout(LayoutKind.Explicit)] struct INPUTU { [FieldOffset(0)] public MOUSEINPUT mi; [FieldOffset(0)] public KEYBDINPUT ki; }
  [StructLayout(LayoutKind.Sequential)] struct INPUT { public uint type; public INPUTU u; }
  [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint n, INPUT[] inputs, int size);
  public static void SelfTest() {
    for (int i = 0; i < 2; i++) {
      var a = new INPUT[1]; a[0].type = 1; a[0].u.ki.wScan = 0x64; a[0].u.ki.dwFlags = (i == 0 ? 0u : 2u) | 8u;
      Write(string.Format("{0,8} SELFTEST SendInput F13 {1} -> {2}", Clock.ElapsedMilliseconds, i == 0 ? "down" : "up", SendInput(1, a, Marshal.SizeOf(typeof(INPUT)))));
      System.Threading.Thread.Sleep(150);
    }
  }

  // ---- raw input ----
  [StructLayout(LayoutKind.Sequential)] struct RAWINPUTDEVICE { public ushort usUsagePage; public ushort usUsage; public uint dwFlags; public IntPtr hwndTarget; }
  [StructLayout(LayoutKind.Sequential)] struct RAWINPUTHEADER { public uint dwType; public uint dwSize; public IntPtr hDevice; public IntPtr wParam; }
  [StructLayout(LayoutKind.Sequential)] struct RAWKEYBOARD { public ushort MakeCode; public ushort Flags; public ushort Reserved; public ushort VKey; public uint Message; public uint ExtraInformation; }
  [DllImport("user32.dll", SetLastError = true)] static extern bool RegisterRawInputDevices(RAWINPUTDEVICE[] devices, uint count, uint size);
  [DllImport("user32.dll")] static extern uint GetRawInputData(IntPtr hRaw, uint command, IntPtr data, ref uint size, uint headerSize);
  public sealed class Sink : NativeWindow {
    public Sink() { CreateHandle(new CreateParams()); }
    public void Register() {
      var d = new RAWINPUTDEVICE[] { new RAWINPUTDEVICE { usUsagePage = 1, usUsage = 6, dwFlags = 0x100, hwndTarget = Handle } };  // RIDEV_INPUTSINK
      if (!RegisterRawInputDevices(d, 1, (uint)Marshal.SizeOf(typeof(RAWINPUTDEVICE)))) throw new Exception("RegisterRawInputDevices failed " + Marshal.GetLastWin32Error());
    }
    protected override void WndProc(ref Message m) {
      if (m.Msg == 0x00FF) {   // WM_INPUT
        WmInput++;
        try {
        uint size = 0; uint head = (uint)Marshal.SizeOf(typeof(RAWINPUTHEADER));
        GetRawInputData(m.LParam, 0x10000003, IntPtr.Zero, ref size, head);
        IntPtr buf = Marshal.AllocHGlobal((int)size);
        try {
          if (GetRawInputData(m.LParam, 0x10000003, buf, ref size, head) == size) {
            RAWINPUTHEADER h = (RAWINPUTHEADER)Marshal.PtrToStructure(buf, typeof(RAWINPUTHEADER));
            if (h.dwType == 1) {
              RAWKEYBOARD k = (RAWKEYBOARD)Marshal.PtrToStructure(IntPtr.Add(buf, (int)head), typeof(RAWKEYBOARD));
              if (Interesting(k.VKey, k.MakeCode)) {
                Write(string.Format("{0,8} RAW {1} make=0x{2:X2} vk=0x{3:X2} msg=0x{4:X3} e0={5} e1={6} dev={7:X}", Clock.ElapsedMilliseconds,
                  (k.Flags & 1) != 0 ? "BREAK" : "MAKE ", k.MakeCode, k.VKey, k.Message, (k.Flags & 2) != 0 ? 1 : 0, (k.Flags & 4) != 0 ? 1 : 0, h.hDevice.ToInt64()));
              }
            }
          }
        } finally { Marshal.FreeHGlobal(buf); }
        } catch (Exception e) { Error = e.ToString(); }
      }
      base.WndProc(ref m);
    }
  }
}
'@
Set-Content -Path $log -Value ("started; keyboardDelay=" + [Windows.Forms.SystemInformation]::KeyboardDelay + " (repeat delay step 0-3); layouts=" +
  (([Windows.Forms.InputLanguage]::InstalledInputLanguages | ForEach-Object { $_.Handle.ToInt64().ToString('X') + ':' + $_.Culture.Name }) -join ','))
[KeyLogs]::Path = $log
[KeyLogs]::InstallHook()
$sink = New-Object KeyLogs+Sink
$sink.Register()
[KeyLogs]::Write(('{0,8} registered raw input; message window 0x{1:X}' -f [KeyLogs]::Clock.ElapsedMilliseconds, $sink.Handle.ToInt64()))
Set-Content -Path (Join-Path $Out 'ready.txt') -Value 'ready'
[KeyLogs]::SelfTest()
$timer = [Windows.Forms.Timer]::new(); $timer.Interval = 200
$deadline = [DateTime]::UtcNow.AddSeconds(@SECONDS@)
$timer.Add_Tick({ if ((Test-Path -LiteralPath (Join-Path $Out 'stop')) -or [DateTime]::UtcNow -gt $deadline) { $timer.Stop(); [Windows.Forms.Application]::ExitThread() } })
$timer.Start()
[Windows.Forms.Application]::Run()
[KeyLogs]::RemoveHook()
Add-Content -Path $log -Value ("ended; lines logged = " + [KeyLogs]::Count + "; WM_INPUT received = " + [KeyLogs]::WmInput + "; error = " + [KeyLogs]::Error)
'done' | Set-Content (Join-Path $Out 'done.txt')
