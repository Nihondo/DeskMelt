// DeskMelt Key Probe for Windows (G-70 / W-91): a text window for tests that records every key and every piece of text it gets,
// the same files as KeyProbe.swift (the contract is in docs/ref/keyprobe.md): ready.json, events.jsonl, status.json, done.json,
// and numbered commands cmd-0001.json … that are answered with `ack`.
//
// It is compiled on the PC by keyprobe_win.ps1 (Add-Type, Windows PowerShell 5.1 = C# 5: no string interpolation, no ?.), and
// run in the signed-in desktop session (a DesktopTask). The text control is RichEdit (RICHEDIT50W) in plain-text mode with
// multi-level undo: a plain EDIT has no Ctrl+A in a multi-line box and one level of undo only.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Forms;

namespace DeskMeltKeyProbe
{
    static class Native
    {
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr LoadLibrary(string name);
        [DllImport("user32.dll")] public static extern short GetKeyState(int vk);
        [DllImport("user32.dll")] public static extern IntPtr GetKeyboardLayout(uint thread);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr LoadKeyboardLayout(string klid, uint flags);
        [DllImport("user32.dll")] public static extern IntPtr ActivateKeyboardLayout(IntPtr hkl, uint flags);
        [DllImport("user32.dll")] public static extern int GetKeyboardType(int kind);
        [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr hwnd, int msg, IntPtr wparam, IntPtr lparam);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr hwnd, int msg, IntPtr wparam, string lparam);
        [DllImport("user32.dll", SetLastError = true)] public static extern IntPtr SendMessageTimeout(IntPtr hwnd, int msg, IntPtr wparam, IntPtr lparam, uint flags, uint timeout, out IntPtr result);
        [DllImport("imm32.dll")] public static extern IntPtr ImmGetDefaultIMEWnd(IntPtr hwnd);
        [DllImport("imm32.dll")] public static extern IntPtr ImmGetContext(IntPtr hwnd);
        [DllImport("imm32.dll")] public static extern bool ImmReleaseContext(IntPtr hwnd, IntPtr himc);
        [DllImport("imm32.dll")] public static extern bool ImmSetOpenStatus(IntPtr himc, bool open);
        [DllImport("imm32.dll", CharSet = CharSet.Unicode)] public static extern int ImmGetCompositionString(IntPtr himc, uint index, byte[] buffer, int length);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextLength(IntPtr hwnd);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder text, int max);

        // The text of a control, with the line breaks of RichEdit (a lone CR) as LF, like the Mac probe.
        public static string GetWindowTextSafe(IntPtr hwnd)
        {
            int length = GetWindowTextLength(hwnd);
            var text = new StringBuilder(length + 1);
            GetWindowText(hwnd, text, length + 1);
            return text.ToString().Replace("\r\n", "\n").Replace("\r", "\n");
        }
    }

    // Writes the files. Everything runs on the UI thread.
    class Recorder
    {
        public readonly string Directory;
        readonly Stopwatch clock = Stopwatch.StartNew();
        readonly StreamWriter events;
        int seq;

        public Recorder(string directory)
        {
            Directory = directory;
            System.IO.Directory.CreateDirectory(directory);
            events = new StreamWriter(new FileStream(Path.Combine(directory, "events.jsonl"), FileMode.Create, FileAccess.Write, FileShare.ReadWrite), new UTF8Encoding(false));
            events.AutoFlush = true;
        }

        public long ElapsedMs { get { return clock.ElapsedMilliseconds; } }

        public void Event(string kind, params object[] fields)
        {
            seq++;
            var line = new SortedDictionary<string, object>();
            line["kind"] = kind;
            line["seq"] = seq;
            line["t_ms"] = ElapsedMs;
            for (int i = 0; i + 1 < fields.Length; i += 2) line[(string)fields[i]] = fields[i + 1];
            events.Write(Json.Write(line));
            events.Write("\n");
        }

        // Written to a temporary file and moved into place: a reader never sees half of it.
        public void Write(string name, IDictionary<string, object> value)
        {
            string path = Path.Combine(Directory, name);
            string temp = path + ".tmp";
            File.WriteAllText(temp, Json.Write(value), new UTF8Encoding(false));
            if (File.Exists(path)) File.Replace(temp, path, null); else File.Move(temp, path);
        }
    }

    // A small JSON writer and reader (no System.Text.Json / Web.Extensions in the way): objects, arrays, strings, numbers, booleans.
    static class Json
    {
        public static string Write(object value)
        {
            var sb = new StringBuilder();
            Append(sb, value);
            return sb.ToString();
        }

        static void Append(StringBuilder sb, object value)
        {
            if (value == null) { sb.Append("null"); return; }
            if (value is string) { AppendString(sb, (string)value); return; }
            if (value is bool) { sb.Append((bool)value ? "true" : "false"); return; }
            if (value is int || value is long || value is uint || value is short || value is byte) { sb.Append(Convert.ToString(value, CultureInfo.InvariantCulture)); return; }
            var dictionary = value as IDictionary<string, object>;
            if (dictionary != null)
            {
                sb.Append('{');
                bool first = true;
                var keys = new List<string>(dictionary.Keys);
                keys.Sort(StringComparer.Ordinal);
                foreach (string key in keys)
                {
                    if (!first) sb.Append(',');
                    first = false;
                    AppendString(sb, key);
                    sb.Append(':');
                    Append(sb, dictionary[key]);
                }
                sb.Append('}');
                return;
            }
            var list = value as System.Collections.IEnumerable;
            if (list != null)
            {
                sb.Append('[');
                bool first = true;
                foreach (object item in list)
                {
                    if (!first) sb.Append(',');
                    first = false;
                    Append(sb, item);
                }
                sb.Append(']');
                return;
            }
            AppendString(sb, value.ToString());
        }

        static void AppendString(StringBuilder sb, string s)
        {
            sb.Append('"');
            foreach (char c in s)
            {
                switch (c)
                {
                    case '"': sb.Append("\\\""); break;
                    case '\\': sb.Append("\\\\"); break;
                    case '\n': sb.Append("\\n"); break;
                    case '\r': sb.Append("\\r"); break;
                    case '\t': sb.Append("\\t"); break;
                    default:
                        if (c < 0x20) sb.Append("\\u").Append(((int)c).ToString("x4")); else sb.Append(c);
                        break;
                }
            }
            sb.Append('"');
        }

        // Reads {"cmd": "...", "mode": "..."}: only flat objects of strings (what the commands are).
        public static Dictionary<string, string> ReadFlat(string text)
        {
            var result = new Dictionary<string, string>();
            int i = text.IndexOf('{');
            if (i < 0) return null;
            i++;
            while (true)
            {
                string key = ReadString(text, ref i);
                if (key == null) break;
                while (i < text.Length && text[i] != ':') i++;
                i++;
                while (i < text.Length && char.IsWhiteSpace(text[i])) i++;
                if (i >= text.Length) return null;
                string value;
                if (text[i] == '"') value = ReadString(text, ref i);
                else
                {
                    int start = i;
                    while (i < text.Length && text[i] != ',' && text[i] != '}') i++;
                    value = text.Substring(start, i - start).Trim();
                }
                if (value == null) return null;
                result[key] = value;
            }
            return text.TrimEnd().EndsWith("}") ? result : null;
        }

        static string ReadString(string text, ref int i)
        {
            while (i < text.Length && text[i] != '"') { if (text[i] == '}') return null; i++; }
            if (i >= text.Length) return null;
            i++;
            var sb = new StringBuilder();
            while (i < text.Length && text[i] != '"')
            {
                if (text[i] == '\\' && i + 1 < text.Length) { i++; sb.Append(text[i] == 'n' ? '\n' : text[i]); }
                else sb.Append(text[i]);
                i++;
            }
            if (i >= text.Length) return null;
            i++;
            return sb.ToString();
        }
    }

    // RichEdit as a plain-text, multi-level-undo box that tells the recorder what reaches it.
    class ProbeBox : Control
    {
        const int WM_INPUTLANGCHANGE = 0x51, WM_KEYDOWN = 0x100, WM_KEYUP = 0x101, WM_CHAR = 0x102, WM_SYSKEYDOWN = 0x104, WM_SYSKEYUP = 0x105,
                  WM_SYSCHAR = 0x106, WM_IME_STARTCOMPOSITION = 0x10D, WM_IME_ENDCOMPOSITION = 0x10E, WM_IME_COMPOSITION = 0x10F, WM_IME_NOTIFY = 0x282;
        const int EM_EMPTYUNDOBUFFER = 0xCD, EM_SETTEXTMODE = 0x459, EM_GETSEL = 0xB0, EM_SETLANGOPTIONS = 0x478, EM_AUTOURLDETECT = 0x45B;
        const int TM_PLAINTEXT = 1, TM_MULTILEVELUNDO = 8;
        const uint GCS_COMPSTR = 0x8, GCS_RESULTSTR = 0x800;
        const int GCS_COMPSTR_FLAG = 0x8, GCS_RESULTSTR_FLAG = 0x800;

        public Recorder Recorder;
        public Action SourceMayHaveChanged;

        static ProbeBox() { Native.LoadLibrary("msftedit.dll"); }

        // RichEdit paints itself: with Control's default UserPaint, WinForms answered WM_PAINT by filling the background and the
        // typed text never showed although the control held it (W-113). TextBoxBase turns UserPaint off for the same reason.
        public ProbeBox() { SetStyle(ControlStyles.UserPaint, false); }

        protected override CreateParams CreateParams
        {
            get
            {
                CreateParams cp = base.CreateParams;
                cp.ClassName = "RICHEDIT50W";
                // WS_VSCROLL | ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN | ES_NOHIDESEL
                cp.Style |= 0x00200000 | 0x0004 | 0x0040 | 0x1000 | 0x0100;
                cp.ExStyle |= 0x200; // WS_EX_CLIENTEDGE
                return cp;
            }
        }

        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            Native.SendMessage(Handle, EM_SETTEXTMODE, (IntPtr)(TM_PLAINTEXT | TM_MULTILEVELUNDO), IntPtr.Zero);
            Native.SendMessage(Handle, EM_AUTOURLDETECT, IntPtr.Zero, IntPtr.Zero);
            Native.SendMessage(Handle, EM_SETLANGOPTIONS, IntPtr.Zero, IntPtr.Zero); // no automatic keyboard / font switching
        }

        protected override bool IsInputKey(Keys keyData) { return true; }
        protected override bool IsInputChar(char charCode) { return true; }

        public string TextNow { get { return Native.GetWindowTextSafe(Handle); } }

        public void ClearText()
        {
            Native.SendMessage(Handle, 0xC, IntPtr.Zero, ""); // WM_SETTEXT
            Native.SendMessage(Handle, EM_EMPTYUNDOBUFFER, IntPtr.Zero, IntPtr.Zero);
        }

        public void Selection(out int start, out int end)
        {
            IntPtr s = Marshal.AllocHGlobal(8);
            try
            {
                Native.SendMessage(Handle, EM_GETSEL, s, (IntPtr)((long)s + 4));
                start = Marshal.ReadInt32(s);
                end = Marshal.ReadInt32(s, 4);
            }
            finally { Marshal.FreeHGlobal(s); }
        }

        static List<string> Mods()
        {
            var mods = new List<string>();
            if ((Native.GetKeyState(0x10) & 0x8000) != 0) mods.Add("shift");
            if ((Native.GetKeyState(0x11) & 0x8000) != 0) mods.Add("ctrl");
            if ((Native.GetKeyState(0x12) & 0x8000) != 0) mods.Add("alt");
            if ((Native.GetKeyState(0x5B) & 0x8000) != 0 || (Native.GetKeyState(0x5C) & 0x8000) != 0) mods.Add("meta");
            if ((Native.GetKeyState(0x14) & 1) != 0) mods.Add("caps");
            return mods;
        }

        protected override void WndProc(ref Message m)
        {
            if (Recorder != null) Log(ref m);
            base.WndProc(ref m);
        }

        void Log(ref Message m)
        {
            switch (m.Msg)
            {
                case WM_KEYDOWN:
                case WM_SYSKEYDOWN:
                case WM_KEYUP:
                case WM_SYSKEYUP:
                    {
                        long lp = (long)m.LParam;
                        bool down = m.Msg == WM_KEYDOWN || m.Msg == WM_SYSKEYDOWN;
                        var fields = new List<object> { "phase", down ? "down" : "up", "vk", (int)m.WParam, "scan", (int)((lp >> 16) & 0xFF),
                            "extended", ((lp >> 24) & 1) != 0, "mods", Mods(), "sys", m.Msg == WM_SYSKEYDOWN || m.Msg == WM_SYSKEYUP };
                        if (down) { fields.Add("repeat"); fields.Add(((lp >> 30) & 1) != 0); }
                        Recorder.Event("key", fields.ToArray());
                        break;
                    }
                case WM_CHAR:
                case WM_SYSCHAR:
                    Recorder.Event("text", "text", ((char)(int)m.WParam).ToString(), "marked", false, "via", "char");
                    break;
                case WM_IME_STARTCOMPOSITION:
                    Recorder.Event("composition", "text", "", "phase", "start");
                    break;
                case WM_IME_COMPOSITION:
                    {
                        long lp = (long)m.LParam;
                        IntPtr himc = Native.ImmGetContext(Handle);
                        if (himc != IntPtr.Zero)
                        {
                            if ((lp & GCS_COMPSTR_FLAG) != 0) Recorder.Event("composition", "text", ReadComposition(himc, GCS_COMPSTR));
                            if ((lp & GCS_RESULTSTR_FLAG) != 0) Recorder.Event("text", "text", ReadComposition(himc, GCS_RESULTSTR), "marked", false, "via", "ime");
                            Native.ImmReleaseContext(Handle, himc);
                        }
                        break;
                    }
                case WM_IME_ENDCOMPOSITION:
                    Recorder.Event("composition", "text", "", "phase", "end");
                    break;
                case WM_IME_NOTIFY:
                case WM_INPUTLANGCHANGE:
                    if (SourceMayHaveChanged != null) SourceMayHaveChanged();
                    break;
            }
        }

        static string ReadComposition(IntPtr himc, uint index)
        {
            int size = Native.ImmGetCompositionString(himc, index, null, 0);
            if (size <= 0) return "";
            var buffer = new byte[size];
            Native.ImmGetCompositionString(himc, index, buffer, size);
            return Encoding.Unicode.GetString(buffer);
        }
    }

    class ProbeForm : Form
    {
        readonly Recorder recorder;
        readonly ProbeBox box = new ProbeBox();
        readonly string title;
        int lastAck;
        string lastText = "";
        string lastMode = "";
        string wantedLayout;

        public ProbeForm(Recorder recorder, string title, string layout)
        {
            this.recorder = recorder;
            this.title = title;
            wantedLayout = layout;
            Text = title;
            ClientSize = new System.Drawing.Size(640, 360);
            StartPosition = FormStartPosition.CenterScreen;
            box.Dock = DockStyle.Fill;
            box.Recorder = recorder;
            box.SourceMayHaveChanged = NoteSource;
            Controls.Add(box);
            Shown += OnShown;
        }

        void OnShown(object sender, EventArgs e)
        {
            // The input language of this thread decides the characters the scan codes of the server give, and whether the Japanese
            // IME exists: the layout is chosen here and written to ready.json, not left to what the PC happens to have active.
            if (wantedLayout == "ja-JP") Native.ActivateKeyboardLayout(Native.LoadKeyboardLayout("00000411", 1), 0);
            else if (wantedLayout == "en-US") Native.ActivateKeyboardLayout(Native.LoadKeyboardLayout("00000409", 1), 0);
            box.Focus();
            lastMode = SourceMode();
            recorder.Write("ready.json", ReadyInfo());
            var timer = new Timer { Interval = 150 };
            timer.Tick += delegate { Tick(); };
            timer.Start();
            Tick();
        }

        public string LayoutName
        {
            get
            {
                long hkl = (long)Native.GetKeyboardLayout(0);
                return (hkl & 0xFFFF).ToString("X4") + ":" + ((hkl >> 16) & 0xFFFF).ToString("X4");
            }
        }

        // "japanese" when the Japanese layout is active and its IME is on and in native input; "abc" otherwise.
        string SourceMode()
        {
            long hkl = (long)Native.GetKeyboardLayout(0);
            if ((hkl & 0x3FF) != 0x11) return "abc";
            return ImeOpen() ? "japanese" : "abc";
        }

        bool ImeOpen()
        {
            IntPtr ime = Native.ImmGetDefaultIMEWnd(box.Handle);
            if (ime == IntPtr.Zero) return false;
            IntPtr result;
            // WM_IME_CONTROL = 0x283, IMC_GETOPENSTATUS = 5
            if (Native.SendMessageTimeout(ime, 0x283, (IntPtr)5, IntPtr.Zero, 2, 300, out result) == IntPtr.Zero) return false;
            return result != IntPtr.Zero;
        }

        void NoteSource()
        {
            string mode = SourceMode();
            if (mode == lastMode) return;
            lastMode = mode;
            recorder.Event("source", "id", LayoutName, "mode", mode);
        }

        Dictionary<string, object> ReadyInfo()
        {
            var ready = new Dictionary<string, object>();
            ready["platform"] = "windows";
            ready["pid"] = Process.GetCurrentProcess().Id;
            ready["title"] = title;
            ready["windowNumber"] = (long)Handle;
            ready["undo"] = true;
            ready["richText"] = false;
            ready["control"] = "RICHEDIT50W";
            ready["layout"] = LayoutName;
            ready["keyboardType"] = Native.GetKeyboardType(0);
            ready["keyboardSubType"] = Native.GetKeyboardType(1);
            var source = new Dictionary<string, object>();
            source["id"] = LayoutName;
            source["mode"] = SourceMode();
            ready["source"] = source;
            return ready;
        }

        void Tick()
        {
            NoteSource();
            ProcessCommands();
            string text = box.TextNow;
            if (text != lastText)
            {
                lastText = text;
                recorder.Event("change", "text", text);
            }
            int start, end;
            box.Selection(out start, out end);
            var status = new Dictionary<string, object>();
            status["text"] = text;
            var selection = new Dictionary<string, object>();
            selection["location"] = start;
            selection["length"] = end - start;
            status["selection"] = selection;
            status["composition"] = "";
            var source = new Dictionary<string, object>();
            source["id"] = LayoutName;
            source["mode"] = SourceMode();
            status["source"] = source;
            var held = new List<string>();
            foreach (string name in ProbeBoxMods()) if (name != "caps") held.Add(name);
            status["mods"] = held;
            status["focused"] = ContainsFocus && Form.ActiveForm == this;
            status["ack"] = lastAck;
            status["t_ms"] = recorder.ElapsedMs;
            recorder.Write("status.json", status);
        }

        static List<string> ProbeBoxMods()
        {
            var mods = new List<string>();
            if ((Native.GetKeyState(0x10) & 0x8000) != 0) mods.Add("shift");
            if ((Native.GetKeyState(0x11) & 0x8000) != 0) mods.Add("ctrl");
            if ((Native.GetKeyState(0x12) & 0x8000) != 0) mods.Add("alt");
            if ((Native.GetKeyState(0x5B) & 0x8000) != 0 || (Native.GetKeyState(0x5C) & 0x8000) != 0) mods.Add("meta");
            return mods;
        }

        void ProcessCommands()
        {
            string[] files = Directory.GetFiles(recorder.Directory, "cmd-*.json");
            Array.Sort(files, StringComparer.Ordinal);
            foreach (string file in files)
            {
                string name = Path.GetFileNameWithoutExtension(file);
                int number;
                if (!int.TryParse(name.Substring(4), out number) || number <= lastAck) continue;
                Dictionary<string, string> command = null;
                try { command = Json.ReadFlat(File.ReadAllText(file)); } catch (IOException) { }
                if (command == null) continue; // not written completely yet: tried again at the next tick
                Run(command);
                lastAck = number;
                string cmd;
                recorder.Event("ack", "n", number, "cmd", command.TryGetValue("cmd", out cmd) ? cmd : "");
            }
        }

        void Run(Dictionary<string, string> command)
        {
            string cmd;
            command.TryGetValue("cmd", out cmd);
            switch (cmd)
            {
                case "clear":
                    box.ClearText();
                    box.Focus();
                    break;
                case "source":
                    {
                        string mode;
                        command.TryGetValue("mode", out mode);
                        if (mode == "japanese")
                        {
                            Native.ActivateKeyboardLayout(Native.LoadKeyboardLayout("00000411", 1), 0);
                            SetImeOpen(true);
                        }
                        else SetImeOpen(false);
                        break;
                    }
                case "stop":
                    Close();
                    break;
            }
        }

        void SetImeOpen(bool open)
        {
            IntPtr himc = Native.ImmGetContext(box.Handle);
            if (himc == IntPtr.Zero) return;
            Native.ImmSetOpenStatus(himc, open);
            Native.ImmReleaseContext(box.Handle, himc);
        }
    }

    public static class Program
    {
        // Run(outDir, title, deadlineSeconds, layout): layout is "ja-JP", "en-US" or "keep". Returns when the window closes.
        public static void Run(string outDir, string title, int deadlineSeconds, string layout)
        {
            // WinForms and the IME want a single-threaded apartment; PowerShell's own thread is not one.
            Exception failure = null;
            var thread = new System.Threading.Thread(delegate ()
            {
                try { RunOnThisThread(outDir, title, deadlineSeconds, layout); }
                catch (Exception e) { failure = e; }
            });
            thread.SetApartmentState(System.Threading.ApartmentState.STA);
            thread.Start();
            thread.Join();
            if (failure != null) throw failure;
        }

        static void RunOnThisThread(string outDir, string title, int deadlineSeconds, string layout)
        {
            var recorder = new Recorder(outDir);
            Application.EnableVisualStyles();
            var form = new ProbeForm(recorder, title, layout);
            if (deadlineSeconds > 0)
            {
                var deadline = new Timer { Interval = deadlineSeconds * 1000 };
                deadline.Tick += delegate { form.Close(); };
                deadline.Start();
            }
            Application.Run(form);
            var done = new Dictionary<string, object>();
            done["t_ms"] = recorder.ElapsedMs;
            recorder.Write("done.json", done);
        }
    }
}
