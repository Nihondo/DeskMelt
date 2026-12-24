#!/usr/bin/env python3
"""Remap Rust build paths and check files or archives for local paths."""

import argparse
import os
from pathlib import Path
import re
import subprocess
import sys
import zipfile


ROOT = Path(__file__).resolve().parents[1]
ARCHIVES = (".zip", ".apk", ".aab", ".ipa")


def path_mappings():
    home = Path.home()
    paths = [(home, "/build/home"), (ROOT, "/build/DeskMelt"),
             (Path(os.environ.get("CARGO_HOME") or home / ".cargo"), "/build/cargo")]
    for name, destination in (("CARGO_TARGET_DIR", "/build/target"), ("TMPDIR", "/build/temp")):
        if os.environ.get(name):
            paths.append((Path(os.environ[name]), destination))
    mappings = {}
    for path, destination in paths:
        path = path.expanduser().absolute()
        for spelling in (path, path.resolve()):
            # /tmp is a system path used by the running app too.
            if spelling.anchor == str(spelling) or str(spelling) in ("/tmp", "/private/tmp"):
                continue
            mappings[str(spelling)] = destination
    # rustc uses the last matching prefix, so pass the most specific one last.
    return sorted(mappings.items(), key=lambda entry: len(entry[0]))


def run_rust(command, mappings):
    env = os.environ.copy()
    if "CARGO_ENCODED_RUSTFLAGS" in env:
        flags = env["CARGO_ENCODED_RUSTFLAGS"].split("\x1f") if env["CARGO_ENCODED_RUSTFLAGS"] else []
    else:
        flags = env.get("RUSTFLAGS", "").split()
    flags.extend(f"--remap-path-prefix={source}={destination}" for source, destination in mappings)
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    return subprocess.run(command, env=env).returncode


def contains_prefix(stream, pattern, overlap):
    tail = b""
    for block in iter(lambda: stream.read(1024 * 1024), b""):
        data = tail + block
        if pattern.search(data):
            return True
        tail = data[-overlap:]
    return False


def scan_stream(name, stream, pattern, overlap):
    if name.lower().endswith(ARCHIVES):
        with zipfile.ZipFile(stream) as archive:
            for entry in archive.infolist():
                if pattern.search(entry.filename.encode("utf-8")):
                    yield f"{name}!{entry.filename}"
                    continue
                if not entry.is_dir():
                    with archive.open(entry) as contents:
                        yield from scan_stream(f"{name}!{entry.filename}", contents, pattern, overlap)
    elif contains_prefix(stream, pattern, overlap):
        yield name


def check_paths(paths, mappings, markers=()):
    needles = [prefix + os.sep for prefix, _ in mappings] + list(markers)
    encoded = [needle.encode(encoding) for needle in needles for encoding in ("utf-8", "utf-16-le")]
    pattern = re.compile(b"|".join(re.escape(needle) for needle in encoded), re.IGNORECASE)
    overlap = max(map(len, encoded))
    matches = []
    for path in paths:
        if not path.exists():
            raise ValueError(f"Build output does not exist: {path.name}")
        path = path.resolve()
        files = path.rglob("*") if path.is_dir() else (path,)
        for file in files:
            if file.is_file() and not file.is_symlink():
                relative = file.relative_to(path).as_posix() if path.is_dir() else None
                name = f"{path.name}/{relative}" if relative is not None else path.name
                if relative is not None and pattern.search(relative.encode("utf-8")):
                    matches.append(name)
                    continue
                with file.open("rb") as stream:
                    matches.extend(scan_stream(name, stream, pattern, overlap))
    for name in matches:
        print(f"Local path or private marker found in {name}", file=sys.stderr)
    return 1 if matches else 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="mode", required=True)
    rust = commands.add_parser("rust", help="run a Cargo command with path mappings")
    rust.add_argument("command", nargs=argparse.REMAINDER)
    check = commands.add_parser("check", help="scan build outputs for local paths")
    check.add_argument("paths", nargs="+", type=Path)
    check.add_argument("--markers-file", type=Path, help="also check these local strings, one per line")
    args = parser.parse_args()
    mappings = path_mappings()
    if args.mode == "rust":
        command = args.command[1:] if args.command[:1] == ["--"] else args.command
        if not command:
            parser.error("rust requires a command")
        return run_rust(command, mappings)
    markers = args.markers_file.read_text(encoding="utf-8").splitlines() if args.markers_file else ()
    return check_paths(args.paths, mappings, (line for line in markers if line.strip()))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, zipfile.BadZipFile) as error:
        print(error, file=sys.stderr)
        sys.exit(1)
