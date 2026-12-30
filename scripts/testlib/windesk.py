"""Run a PowerShell script in a Windows host's signed-in desktop session (SSH is session 0, where
GUI, cursor and input state are not visible).

    with DesktopTask("operator@windows-pc", PROBE_PS1, log=t.log) as task:
        task.start()                 # registers an interactive task and starts it via Task Scheduler COM RunEx
        ...                          # do things while it runs (e.g. MCP moves)
        task.wait("done.txt", 30)    # the script writes its files into $env:DM_OUT... see below
        files = task.fetch(t.dir)    # copies the output folder back
    # the task and its temporary folder are removed on exit

The script receives its output folder as its first argument (`param($Out)`); write files there and
create the marker file last. Only the owned desktop session of the SSH user is used (it must be unique)."""
import pathlib
import subprocess
import tempfile
import time
import uuid

from .shell import ps, run


class DesktopTask:
    def __init__(self, host, script, log=None, time_limit_minutes=3, system=False, elevated=False):
        self.host, self.script, self.log = host, script, log or (lambda m: None)
        self.limit = time_limit_minutes
        # Run the task as LocalSystem instead of the signed-in user (needs an elevated SSH session). Used only to study
        # access to the secure desktop (UAC); still launched into the interactive session with RunEx.
        self.system = system
        # Run the task as administrator (the user's full token), without a UAC prompt: an app the script starts is then one
        # that UIPI keeps the server's input from (W-136). Needs an elevated SSH session.
        self.elevated = elevated
        self.id = uuid.uuid4().hex[:8]
        self.task = f"DeskMelt-Test-{self.id}"
        self.remote = None  # Windows path
        self.started = False

    def _scp_path(self):
        return self.remote.replace("\\", "/")

    def __enter__(self):
        temp = ps(self.host, "[IO.Path]::GetTempPath().TrimEnd('\\')", log=self.log)
        self.remote = f"{temp}\\dm-task-{self.id}"
        ps(self.host, f"New-Item -ItemType Directory -Force -Path '{self.remote}\\out' | Out-Null", log=self.log)
        with tempfile.TemporaryDirectory() as d:
            local = pathlib.Path(d) / "task.ps1"
            local.write_text(self.script, encoding="utf-8-sig")
            run(["scp", "-q", str(local), f"{self.host}:{self._scp_path()}/task.ps1"], timeout=60, check=True, log=self.log)
        return self

    def start(self, session_id=True):
        # session_id=False starts the task without binding it to the interactive session id (RunEx flag 4): a SYSTEM
        # task then runs in session 0, from where it can place a worker on the interactive window station itself.
        run = "$sc.GetFolder('\\').GetTask('%s').RunEx($null,4,[int]$s[0],$null)" % self.task if session_id \
            else "$sc.GetFolder('\\').GetTask('%s').Run($null)" % self.task
        setup = f"""$id=[Security.Principal.WindowsIdentity]::GetCurrent();
$s=@(Get-CimInstance Win32_Process -Filter "Name='explorer.exe'"|Where-Object {{$_.SessionId -gt 0 -and (Invoke-CimMethod -InputObject $_ -MethodName GetOwnerSid).Sid -eq $id.User.Value}}|Select-Object -ExpandProperty SessionId -Unique);
if($s.Count -ne 1){{throw 'owned desktop session is not unique'}};
$a=New-ScheduledTaskAction -Execute 'powershell.exe' -Argument '-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "{self.remote}\\task.ps1" "{self.remote}\\out"';
{"$p=New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount -RunLevel Highest;" if self.system else "$p=New-ScheduledTaskPrincipal -UserId $id.User.Value -LogonType Interactive -RunLevel " + ("Highest;" if self.elevated else "Limited;")}
$st=New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Minutes {self.limit});
Register-ScheduledTask -TaskName '{self.task}' -Action $a -Principal $p -Settings $st|Out-Null;
$sc=New-Object -ComObject Schedule.Service;$sc.Connect();$null={run}"""
        ps(self.host, setup, log=self.log)
        self.started = True

    def wait(self, marker="done.txt", timeout=60):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if ps(self.host, f"Test-Path '{self.remote}\\out\\{marker}'", check=False) == "True":
                return True
            time.sleep(1.0)
        return False

    def read(self, name):
        """The text of a file of the output folder as it is now, "" while it is not there. A plain `type` over ssh: much quicker
        than a PowerShell per read, for a program that rewrites a status file every 150 ms."""
        # Bytes: cmd.exe's message for a file that is not there is in the PC's code page (Shift-JIS), not UTF-8.
        r = subprocess.run(["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=8", self.host, f'type "{self.remote}\\out\\{name}"'],
                           capture_output=True, timeout=30)
        return r.stdout.decode("utf-8", errors="replace") if r.returncode == 0 else ""

    def write(self, name, text):
        """Puts a file into the output folder (scp), e.g. a numbered command for a program that polls the folder. The program may
        see it half written: it must read again at its next poll."""
        with tempfile.TemporaryDirectory() as d:
            local = pathlib.Path(d) / name
            local.write_text(text, encoding="utf-8")
            run(["scp", "-q", str(local), f"{self.host}:{self._scp_path()}/out/{name}"], timeout=60, check=True, log=self.log)

    def fetch(self, directory):
        directory = pathlib.Path(directory)
        directory.mkdir(parents=True, exist_ok=True)
        run(["scp", "-q", "-r", f"{self.host}:{self._scp_path()}/out/.", str(directory) + "/"], timeout=120, log=self.log)
        return sorted(p.name for p in directory.iterdir())

    def __exit__(self, *exc):
        try:
            ps(self.host, f"Stop-ScheduledTask -TaskName '{self.task}' -EA SilentlyContinue;"
                          f"Unregister-ScheduledTask -TaskName '{self.task}' -Confirm:$false -EA SilentlyContinue;"
                          f"Remove-Item -Recurse -Force '{self.remote}' -EA SilentlyContinue", check=False, log=self.log)
        except Exception as e:  # noqa: BLE001
            self.log(f"DesktopTask cleanup failed: {e}")
        return False
