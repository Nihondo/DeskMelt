"""A small stdio client for `deskmelt-mcp` (newline-delimited JSON-RPC 2.0), so routine MCP
checks run from scripts without a model in the loop.

    with McpClient.installed(config=cfg) as mcp:        # or McpClient([binary, "--config", cfg])
        r = mcp.call("windows", server="mac-vm")
        r.require_ok(); wid = r.data["windows"][0]["windowID"]
        shot = mcp.call("screenshot", server="mac-vm", window_id=wid)
        paths = shot.save_images(t.dir, "shot")          # images stay on disk, not in the transcript
        t.check("title", "Finder" in shot.data["title"])

Image content is never printed; use `Result.summary()` for a bounded one-line description."""
import base64
import json
import pathlib
import queue
import subprocess
import threading

PROTOCOL = "2025-11-25"
# The helper embedded in the installed client app (scripts/build-mcp-mac.sh embeds it at release time).
INSTALLED_BINARY = pathlib.Path("~/Applications/DeskMelt.app/Contents/Helpers/deskmelt-mcp").expanduser()


class McpError(Exception):
    pass


class Result:
    def __init__(self, raw):
        self.raw = raw
        self.is_error = bool(raw.get("isError"))
        self.images = []
        texts = []
        for item in raw.get("content", []):
            if item.get("type") == "text":
                texts.append(item.get("text", ""))
            elif item.get("type") == "image":
                self.images.append((item.get("mimeType", "image/png"), base64.b64decode(item.get("data", ""))))
        self.text = "\n".join(texts)
        self.data = None
        for t in texts:
            try:
                self.data = json.loads(t)
                break
            except ValueError:
                continue

    def require_ok(self):
        if self.is_error:
            raise McpError(f"tool error: {self.text[:300]}")
        return self

    def save_images(self, directory, prefix="image"):
        directory = pathlib.Path(directory)
        directory.mkdir(parents=True, exist_ok=True)
        paths = []
        for i, (mime, blob) in enumerate(self.images, 1):
            ext = {"image/png": "png", "image/jpeg": "jpg"}.get(mime, "bin")
            p = directory / f"{prefix}-{i}.{ext}"
            p.write_bytes(blob)
            paths.append(p)
        return paths

    def summary(self, limit=200):
        head = self.text.replace("\n", " ")[:limit]
        return f"{'ERROR ' if self.is_error else ''}{head}" + (f" [+{len(self.images)} image(s)]" if self.images else "")


class McpClient:
    def __init__(self, argv, env=None, timeout=60, stderr_path=None):
        self.argv, self.env, self.timeout = argv, env, timeout
        self._stderr = open(stderr_path, "ab") if stderr_path else subprocess.DEVNULL
        self._next_id = 0
        self._lines = queue.Queue()
        self.proc = None

    @classmethod
    def installed(cls, config=None, **kwargs):
        """Client for the installed helper (`INSTALLED_BINARY`); `config` is passed as `--config`
        (default: the user's real config, so pass a temporary one for tests that must not touch servers)."""
        if not INSTALLED_BINARY.exists():
            raise McpError(f"installed helper not found: {INSTALLED_BINARY}")
        argv = [str(INSTALLED_BINARY)] + (["--config", str(config)] if config else [])
        return cls(argv, **kwargs)

    def start(self):
        self.proc = subprocess.Popen(self.argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=self._stderr, env=self.env, text=True, bufsize=1)
        threading.Thread(target=self._read, daemon=True).start()
        self.request("initialize", {"protocolVersion": PROTOCOL, "capabilities": {},
                                    "clientInfo": {"name": "deskmelt-testlib", "version": "1"}}, timeout=20)
        self._send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        return self

    def _read(self):
        for line in self.proc.stdout:
            self._lines.put(line)
        self._lines.put(None)

    def _send(self, message):
        try:
            self.proc.stdin.write(json.dumps(message) + "\n")
            self.proc.stdin.flush()
        except (BrokenPipeError, OSError) as e:
            raise McpError(f"server closed its input: {e}") from e

    def request(self, method, params=None, timeout=None):
        self._next_id += 1
        rid = self._next_id
        msg = {"jsonrpc": "2.0", "id": rid, "method": method}
        if params is not None:
            msg["params"] = params
        self._send(msg)
        deadline = timeout if timeout is not None else self.timeout
        while True:
            try:
                line = self._lines.get(timeout=deadline)
            except queue.Empty:
                raise McpError(f"{method}: no reply within {deadline}s") from None
            if line is None:
                raise McpError(f"{method}: server exited")
            try:
                reply = json.loads(line)
            except ValueError:
                continue
            if reply.get("id") != rid:
                continue  # notification or an earlier timed-out request
            if "error" in reply:
                raise McpError(f"{method}: {reply['error'].get('message', reply['error'])}")
            return reply.get("result", {})

    def tools(self):
        return [t["name"] for t in self.request("tools/list").get("tools", [])]

    def call(self, tool, timeout=None, **arguments):
        raw = self.request("tools/call", {"name": tool, "arguments": arguments}, timeout=timeout)
        return Result(raw)

    def close(self):
        if self.proc is None:
            return
        try:
            self.proc.stdin.close()
            self.proc.wait(timeout=5)
        except Exception:  # noqa: BLE001
            self.proc.kill()
        self.proc = None

    def __enter__(self):
        return self.start()

    def __exit__(self, *exc):
        self.close()
        return False
