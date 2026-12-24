"""A minimal raw protocol client for scripted checks that need keys sent without a real client (G-70 contract tests, the live
checks of the Japanese input keys): control messages are JSON frames (kind 1), anything else is dropped. The pairing code is read
from the keychain the way the MCP helper reads it and never logged or printed.

    raw = RawClient("mac-vm.example")            # hello + helloAck
    stream, window_id = raw.open_window("DM-KEYPROBE-run1")
    raw.tap(stream, KEY_A); raw.tap(stream, KEY_A, modifiers=COMMAND)

With `video=True` the video frames (kind 2) are kept too, per stream, as one Annex B stream each (`video_of`, `save_video`),
for the decode checks (`testlib.decode`). For the disconnect checks: `pause()` stops reading and pinging (a client that froze),
`abort()` closes with a reset instead of a FIN, `server_logs()` reads the server's own log (capability `serverLogs`).
File frames (kind 4) are counted per transfer (`file_received`) and never acknowledged, so a server's send stops at its first
window; `send_file()` sends one: the disconnect checks cut a connection in the middle of a transfer either way.

The protocol version is the one in `Packages/DeskMeltKit/Sources/DMProtocol/ProtocolVersion.swift` (`current`): a version that does
not match is refused, so it is read from the source and not kept in a constant that goes stale."""
import json
import pathlib
import re
import socket
import struct
import subprocess
import threading
import time

REPO = pathlib.Path(__file__).resolve().parents[2]
KEY_SERVICE = "com.dmng.deskmelt.DeskMeltClient.pairingCode"

# The wire's key codes (Mac kVK, and DeskMelt's own above 0x7F) and modifier bits.
KEY_A, KEY_B, KEY_C, KEY_V, KEY_Z, KEY_RIGHT, KEY_LEFT, KEY_SPACE, KEY_RETURN = 0x00, 0x0B, 0x08, 0x09, 0x06, 0x7C, 0x7B, 0x31, 0x24
EISU, KANA = 0x66, 0x68
HENKAN, MUHENKAN, TOGGLE, KATAKANA_HIRAGANA = 0x100, 0x101, 0x102, 0x103
SHIFT, CONTROL, OPTION, COMMAND = 0x2_0000, 0x4_0000, 0x8_0000, 0x10_0000
# The modifier keys (kVK) and their bits, in the order they are pressed.
MODIFIER_KEYS = [(0x38, SHIFT), (0x3B, CONTROL), (0x3A, OPTION), (0x37, COMMAND)]


def protocol_version():
    text = (REPO / "Packages/DeskMeltKit/Sources/DMProtocol/ProtocolVersion.swift").read_text(encoding="utf-8")
    match = re.search(r"static let current[^=]*=\s*(\d+)", text)
    if not match:
        raise RuntimeError("the protocol version is not in ProtocolVersion.swift")
    return int(match.group(1))


CODECS = {1: "hevc", 2: "h264"}       # VideoCodec.wireValue


def video_packet(payload):
    """One video frame's payload (`VideoPacket.encoded()`, big-endian: streamID u32, frameSequence u32, captureTime u64, codec u8,
    flags u8 (bit 0 key frame), nalUnitHeaderLength u8, parameter set count u8, each set u16 length + bytes, then the
    length-prefixed NAL units) as a dict with the frame in Annex B (start codes, parameter sets first)."""
    stream, sequence, capture_time, codec, flags, nal_length, set_count = struct.unpack(">IIQBBBB", payload[:20])
    if codec not in CODECS:
        raise ValueError(f"unknown codec {codec}")
    if nal_length not in (1, 2, 4):
        raise ValueError(f"NAL length size {nal_length}")
    out = bytearray()
    i = 20
    for _ in range(set_count):
        n = struct.unpack(">H", payload[i:i + 2])[0]
        if i + 2 + n > len(payload):
            raise ValueError("a parameter set runs past the packet")
        out += b"\0\0\0\1" + payload[i + 2:i + 2 + n]
        i += 2 + n
    while i < len(payload):
        n = int.from_bytes(payload[i:i + nal_length], "big")
        if n == 0 or i + nal_length + n > len(payload):
            raise ValueError("a NAL unit runs past the packet")
        out += b"\0\0\0\1" + payload[i + nal_length:i + nal_length + n]
        i += nal_length + n
    return {"stream": stream, "sequence": sequence, "captureTime": capture_time, "codec": CODECS[codec],
            "isKeyFrame": bool(flags & 1), "annexB": bytes(out)}


def pairing_code(server_host, port=47800, timeout=20):
    """The saved pairing code. A prompt of the keychain waits for the person at the Mac: it is not clicked from here."""
    out = subprocess.run(["security", "find-generic-password", "-s", KEY_SERVICE, "-a", f"{server_host}:{port}", "-w"],
                         capture_output=True, text=True, timeout=timeout)
    if out.returncode != 0 or not out.stdout.strip():
        raise RuntimeError(f"no saved pairing code for {server_host}")
    return out.stdout.strip()


class RawClient:
    def __init__(self, host, port=47800, code=None, name="deskmelt-test", version=None, pings=True, video=False):
        """`pings`: send a ping every second, as the clients do. The servers close a connection that is silent for more than
        30 seconds (G-81, `ServerSilence`); False only for a test of that. `video`: keep the video frames (`video_of`)."""
        self.video = {} if video else None      # streamID -> {"codec", "data", "packets", "keys", "sequences", "times", "bad"}
        self.sock = socket.create_connection((host, port), timeout=10)
        self.sock.settimeout(None)
        self.messages = []
        self.lock = threading.Lock()
        self.send_lock = threading.Lock()
        self.alive = True
        self.reading = threading.Event()    # cleared by pause(): neither reads nor pings
        self.reading.set()
        self.request_id = 0
        self.files = {}                     # transferID -> {"bytes", "frames"} of the file frames that came
        threading.Thread(target=self._read, daemon=True).start()
        try:
            self.send("hello", {"_0": {"protocolVersion": version or protocol_version(), "appVersion": name, "deviceName": name,
                                       "pairingCode": code or pairing_code(host, port)}})
            # Messages sent before the answer to the hello close the connection.
            if self.wait("helloAck", timeout=10) is None:
                raise RuntimeError(f"no helloAck from {host}")
        except BaseException:
            # The caller never gets the client to close: the connection is closed here (agy R18).
            self.close()
            raise
        if pings:
            threading.Thread(target=self._ping, daemon=True).start()

    def _ping(self):
        while self.alive:
            try:
                if self.reading.is_set():
                    self.send("ping", {"clientTime": time.monotonic_ns()})
            except OSError:
                return
            time.sleep(1)

    def _exact(self, n):
        buf = bytearray()
        while len(buf) < n:
            chunk = self.sock.recv(n - len(buf))
            if not chunk:
                raise EOFError("closed")
            buf.extend(chunk)
        return bytes(buf)

    def _read(self):
        try:
            while self.alive:
                self.reading.wait()
                size, kind = struct.unpack(">IB", self._exact(5))
                payload = self._exact(size)
                if kind == 1:
                    with self.lock:
                        self.messages.append((time.monotonic(), json.loads(payload)))
                elif kind == 2 and self.video is not None:
                    self._keep_video(payload)
                elif kind == 4 and len(payload) >= 16:
                    transfer = struct.unpack(">I", payload[:4])[0]
                    with self.lock:
                        got = self.files.setdefault(transfer, {"bytes": 0, "frames": 0})
                        got["bytes"] += len(payload) - 16
                        got["frames"] += 1
        except Exception:  # noqa: BLE001
            self.alive = False

    def _keep_video(self, payload):
        try:
            frame = video_packet(payload)
        except (ValueError, struct.error):
            stream = struct.unpack(">I", payload[:4])[0] if len(payload) >= 4 else 0
            with self.lock:
                self.video.setdefault(stream, self._new_video(None))["bad"] += 1
            return
        with self.lock:
            v = self.video.setdefault(frame["stream"], self._new_video(frame["codec"]))
            v["codec"] = v["codec"] or frame["codec"]
            v["data"] += frame["annexB"]
            v["packets"] += 1
            v["keys"] += frame["isKeyFrame"]
            v["firstIsKey"] = v["firstIsKey"] if v["packets"] > 1 else frame["isKeyFrame"]
            v["sequences"].append(frame["sequence"])
            v["times"].append(frame["captureTime"])
            v["payloads"].append(payload)
        # The server keeps at most a few frames unacknowledged (backpressure): a client acks each one it handled.
        try:
            self.send("frameAck", {"streamID": frame["stream"], "frameSequence": frame["sequence"]})
        except OSError:
            pass

    @staticmethod
    def _new_video(codec):
        return {"codec": codec, "data": bytearray(), "packets": 0, "keys": 0, "firstIsKey": None, "sequences": [], "times": [], "bad": 0,
                "payloads": []}

    def video_of(self, stream):
        """What came for the stream so far (a copy): codec, packets, keys, firstIsKey, sequences, times, bad, data (Annex B),
        payloads (each frame's wire payload as it came, for fixtures)."""
        with self.lock:
            v = (self.video or {}).get(stream) or self._new_video(None)
            return {**v, "data": bytes(v["data"]), "sequences": list(v["sequences"]), "times": list(v["times"]),
                    "payloads": list(v["payloads"])}

    def save_video(self, stream, path):
        """Writes the stream's Annex B to `path` (the suffix is set from the codec: .h264 / .h265) and returns the path."""
        import pathlib as _pathlib
        v = self.video_of(stream)
        path = _pathlib.Path(path).with_suffix(".h265" if v["codec"] == "hevc" else ".h264")
        path.write_bytes(v["data"])
        return path

    def open_stream(self, window_id, codec=None, timeout=10):
        """openStream on a window by ID, asking for `codec` ("h264" / "hevc", None: the server's setting); returns
        (streamID, the codec the server chose) or (None, None)."""
        value = {"windowID": window_id, "clientScale": 1, "priority": "smoothness"}
        if codec:
            value["encoding"] = {"codec": codec, "lowLatency": True, "scale": "oneX", "maxFrameRate": 60}
        before = time.monotonic()
        self.send("openStream", {"_0": value})
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            with self.lock:
                for ts, m in self.messages:
                    started = m.get("streamStarted", {}).get("_0")
                    if ts >= before and started and started["window"]["windowID"] == window_id:
                        return started["streamID"], started["encoding"]["codec"]
            time.sleep(0.05)
        return None, None

    def resize(self, stream, width, height):
        """Asks the server to resize the stream's window (points / DIP)."""
        self.send("resizeWindow", {"size": [width, height], "streamID": stream})

    def close_stream(self, stream):
        self.send("closeStream", {"streamID": stream})

    def stats_sizes(self, stream):
        """The picture sizes the server reported for the stream (`serverStats`), in order, without repeats."""
        sizes = []
        with self.lock:
            for _, m in self.messages:
                stats = m.get("serverStats", {}).get("_0")
                if stats and stats.get("streamID") == stream:
                    size = (stats.get("pixelWidth"), stats.get("pixelHeight"))
                    if not sizes or sizes[-1] != size:
                        sizes.append(size)
        return sizes

    def ended(self, stream):
        """The `streamEnded` for the stream, or None."""
        found = self.find("streamEnded", lambda v: v.get("streamID", (v.get("_0") or {}).get("streamID")) == stream)
        return found[1] if found else None

    def send(self, name, value):
        raw = json.dumps({name: value}, separators=(",", ":")).encode()
        with self.send_lock:
            self.sock.sendall(struct.pack(">IB", len(raw), 1) + raw)

    def find(self, name, pred=lambda v: True):
        with self.lock:
            for ts, msg in self.messages:
                if name in msg and pred(msg[name]):
                    return ts, msg[name]
        return None

    def wait(self, name, pred=lambda v: True, timeout=10):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            found = self.find(name, pred)
            if found:
                return found[1]
            time.sleep(0.05)
        return None

    def open_window(self, title_part, timeout=20):
        """Opens a stream on the window whose title contains `title_part`; returns (streamID, windowID) or None."""
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            self.send("listWindows", {})
            time.sleep(0.6)
            with self.lock:
                lists = [m["windowList"]["_0"] for _, m in self.messages if "windowList" in m]
            for windows in reversed(lists):
                for window in windows:
                    if title_part in window.get("title", ""):
                        wid = window["windowID"]
                        self.send("openStream", {"_0": {"windowID": wid, "clientScale": 1, "priority": "smoothness"}})
                        started = self.wait("streamStarted", lambda v, wid=wid: v["_0"]["window"]["windowID"] == wid, 10)
                        return (started["_0"]["streamID"], wid) if started else None
        return None

    def key(self, stream, code, is_down, is_repeat=False, modifiers=0):
        self.send("input", {"streamID": stream, "event": {"key": {"keyCode": code, "isDown": is_down,
                                                                   "isRepeat": is_repeat, "modifiers": modifiers}}})

    def flags(self, stream, key_code, modifiers):
        """A modifier key went down or up: `modifiers` is the set held afterwards."""
        self.send("input", {"streamID": stream, "event": {"flagsChanged": {"keyCode": key_code, "modifiers": modifiers}}})

    def tap(self, stream, code, modifiers=0, pause=0.06, with_flags=True):
        """A key down and up. With modifiers the way a client sends them: each modifier key goes down first (`flagsChanged`), the key
        carries the set, the modifier keys go up after it (without that the server never hears the modifier let go)."""
        held = [(key, bit) for key, bit in MODIFIER_KEYS if modifiers & bit] if with_flags else []
        down = 0
        for key, bit in held:
            down |= bit
            self.flags(stream, key, down)
        self.key(stream, code, True, modifiers=modifiers)
        time.sleep(pause)
        self.key(stream, code, False, modifiers=modifiers)
        for key, bit in reversed(held):
            down &= ~bit
            self.flags(stream, key, down)

    def hold(self, stream, code, repeats=3, modifiers=0):
        """A held key: the press, its repeats, the release."""
        self.key(stream, code, True, modifiers=modifiers)
        for _ in range(repeats):
            time.sleep(0.04)
            self.key(stream, code, True, is_repeat=True, modifiers=modifiers)
        time.sleep(0.04)
        self.key(stream, code, False, modifiers=modifiers)

    def pause(self):
        """Stops reading and pinging, as a client that froze (the server's sends pile up, it hears nothing). Not undone."""
        self.reading.clear()

    def abort(self):
        """Closes with a reset (SO_LINGER 0) rather than a FIN."""
        self.alive = False
        self.reading.set()      # a paused reader ends too (agy R18)
        self.sock.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
        self.sock.close()

    def capabilities(self):
        """The capabilities the server's helloAck named."""
        found = self.find("helloAck")
        return set(((found[1].get("_0") or {}).get("capabilities") or [])) if found else set()

    def send_file(self, transfer_id, item, offset, data):
        """One file frame (`FilePacket`: transferID u32, itemIndex u32, offset u64, data, big-endian)."""
        payload = struct.pack(">IIQ", transfer_id, item, offset) + data
        with self.send_lock:
            self.sock.sendall(struct.pack(">IB", len(payload), 4) + payload)

    def file_received(self, transfer_id):
        """The bytes and frames of the transfer's file frames so far."""
        with self.lock:
            return dict(self.files.get(transfer_id) or {"bytes": 0, "frames": 0})

    def server_logs(self, since_seconds=60, contains=None, max_lines=400, timeout=15):
        """The server's own recent log lines (`requestLogs`), oldest first, or None when there was no answer."""
        self.request_id += 1
        request = self.request_id
        query = {"sinceSeconds": since_seconds, "maxLines": max_lines} | ({"contains": contains} if contains else {})
        self.send("requestLogs", {"requestID": request, "query": query})
        answer = self.wait("logs", lambda v: v.get("requestID") == request, timeout=timeout)
        return None if answer is None else answer["lines"]

    def close(self):
        self.alive = False
        self.reading.set()      # a paused reader ends too (agy R18)
        try:
            self.sock.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
        self.sock.close()
