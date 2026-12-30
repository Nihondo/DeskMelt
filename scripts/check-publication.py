#!/usr/bin/env python3
"""Check the public source candidate, commits to push, a Git mirror, and release ZIPs."""

import argparse
import hashlib
import io
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile


SCRIPTS = Path(__file__).resolve().parent
ROOT = SCRIPTS.parent  # the repository to check: --repository changes it
TOOLS = ("gitleaks", "betterleaks")
FINDINGS_EXIT = 37
# Both tools read these from the scanned folder too, whatever --gitleaks-ignore-path says.
IGNORE_FILES = (".gitleaksignore", ".betterleaksignore")
ALL_REFS = ("--all",)
RELEASE_FORMATS = {".zip", ".apk", ".aab", ".ipa", ".exe"}


def git(root, *args):
    return subprocess.run(["git", "-C", root, *args], capture_output=True, check=True).stdout


def relative_path(name):
    path = PurePosixPath(name)
    if path.is_absolute() or not path.parts or ".." in path.parts:
        raise ValueError("Expected a path inside the checked directory")
    return Path(path)


def export_source(destination):
    ignored = git(ROOT, "ls-files", "-ci", "-z", "--exclude-standard")
    if ignored:
        raise ValueError("Git still tracks ignored files. Review git ls-files -ci --exclude-standard.")
    files = git(ROOT, "ls-files", "-z", "--cached", "--others", "--exclude-standard")
    for entry in set(filter(None, files.split(b"\0"))):
        path = relative_path(entry.decode("utf-8"))
        src = ROOT / path
        if src.is_symlink() or not src.resolve().is_relative_to(ROOT):
            raise ValueError(f"Review symbolic link or external file before publication: {path}")
        if src.is_dir():
            raise ValueError(f"Review Git submodule before publication: {path}")
        if src.is_file():
            dest = destination / path
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(src, dest)


def markers_from_devices(data):
    markers = set()
    for role, fields in data.items():
        markers.update(fields[key] for key in ("ssh", "address", "client_path", "adb_serial") if fields.get(key))
        if fields.get("name") and not role.startswith("android-"):
            markers.add(fields["name"])
        if "@" in fields.get("ssh", ""):
            markers.add(fields["ssh"].split("@", 1)[1])
        if fields.get("address", "").endswith(".ts.net"):
            markers.add(fields["address"].split(".", 1)[1])
        serial = fields.get("adb_serial", "")
        serial_host = re.fullmatch(r"(\d{1,3}(?:\.\d{1,3}){3}):\d+", serial)
        if serial_host:
            markers.add(serial_host[1])
        client_path = fields.get("client_path", "")
        win_home = re.match(r"(?i)^([a-z]:\\users\\[^\\]+)(?:\\|$)", client_path)
        if win_home:
            prefix = win_home[1]
            markers.update((prefix, prefix + "\\", prefix.replace("\\", "/"), prefix.replace("\\", "/") + "/"))
    return markers


def local_markers(require_local_config=False):
    home = Path.home()
    markers = {str(home) + "/"}
    if len(home.parts) >= 3:
        markers.add(str(home))
    loaded, missing = [], []
    devices = Path(os.environ.get("DESKMELT_LIVE_TEST_CONFIG") or ROOT / "Config/LiveTest.local.json").expanduser()
    if devices.is_file():
        loaded.append(devices.name)
        markers.update(markers_from_devices(json.loads(devices.read_text(encoding="utf-8"))))
    else:
        missing.append(devices.name)
    extra = ROOT / "Config/Publication.local.txt"
    if extra.is_file():
        loaded.append(extra.name)
        markers.update(line.strip() for line in extra.read_text(encoding="utf-8").splitlines()
                       if line.strip() and not line.lstrip().startswith("#"))
    else:
        missing.append(extra.name)
    if require_local_config and missing:
        raise ValueError(f"Required local publication config missing: {', '.join(missing)}")
    markers |= {marker.replace("\\", "\\\\") for marker in markers if "\\" in marker}
    return markers, loaded, missing


def scan_paths(paths, markers):
    result = subprocess.run([sys.executable, "-I", SCRIPTS / "build-paths.py", "check",
                             "--markers-file", markers, *paths], check=False)
    return result.returncode == 0


def read_reviewed():
    # The list beside this script, not the checked repository's: a change under check must not approve itself.
    path = SCRIPTS / "betterleaks-reviewed.json"
    return {(row["rule"], row["path"], row["sha256"]) for row in json.loads(path.read_text(encoding="utf-8"))}


def finding_path(name, target):
    path = Path(name)
    if path.is_absolute():
        path = path.resolve().relative_to(target.resolve())
    return relative_path(path.as_posix())


def reviewed_finding(finding, target, history, reviewed):
    path = finding_path(finding["File"], target)
    rule = finding["RuleID"]
    if (rule, path.as_posix()) not in {(item[0], item[1]) for item in reviewed}:
        return False
    first, last = int(finding["StartLine"]), int(finding["EndLine"])
    if first != last or first < 1:
        return False
    try:
        if history:
            commit = finding["Commit"]
            if not re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", commit):
                return False
            data = git(target, "show", f"{commit}:{path.as_posix()}")
        else:
            data = (target / path).read_bytes()
        digest = hashlib.sha256(data.split(b"\n")[first - 1]).hexdigest()
    except (OSError, IndexError, subprocess.CalledProcessError):
        return False
    return (rule, path.as_posix(), digest) in reviewed


def scan_secrets(target, scratch, history=False, revisions=ALL_REFS, label=None):
    scan = "git" if history else "dir"
    label = label or ("history" if history else "source")
    for name in IGNORE_FILES:
        if os.path.lexists(target / name):
            raise ValueError(f"{label}: remove {name}: it hides findings")
    reviewed = read_reviewed()
    passed = True
    for tool in TOOLS:
        report = scratch / f"{label}-{tool}.json"
        command = [tool, scan, str(target), "--no-banner", "--redact=100", "--report-format=json",
                   "--report-path", str(report), "--config", str(scratch / "rules.toml"),
                   "--gitleaks-ignore-path", str(scratch / "ignore"), "--ignore-gitleaks-allow",
                   "--exit-code", str(FINDINGS_EXIT)]
        if tool == "betterleaks":
            command.append("--validation=false")
        if history:
            command.append("--log-opts=" + " ".join((*revisions, "--full-history", "-m")))
        result = subprocess.run(command, capture_output=True)
        if result.returncode not in (0, FINDINGS_EXIT) or not report.is_file():
            raise ValueError(f"{label}: {tool} could not complete the scan (exit {result.returncode})")
        findings = json.loads(report.read_text(encoding="utf-8")) or []
        if not isinstance(findings, list) or bool(findings) != (result.returncode == FINDINGS_EXIT):
            raise ValueError(f"{label}: unexpected {tool} report or exit code")
        unknown = []
        for item in findings:
            if not reviewed_finding(item, target, history, reviewed):
                unknown.append(item)
        print(f"{label}: {tool}: {len(findings) - len(unknown)} reviewed, {len(unknown)} new", flush=True)
        for item in unknown:
            path = finding_path(item["File"], target)
            print(f"  {item['RuleID']}: {path}:{item['StartLine']}", file=sys.stderr)
        passed &= not unknown
    return passed


def scan_commit_messages(target, scratch, revisions=ALL_REFS, label="history"):
    """The messages of commits, which the tools do not read: their Git scans look only at what a commit changes.
    A finding names the commit as its file."""
    label = f"{label}-messages"
    messages = scratch / label
    messages.mkdir()
    for entry in filter(None, git(target, "log", *revisions, "--full-history", "-z", "--format=%H%n%B").split(b"\0")):
        commit, message = entry.split(b"\n", 1)
        (messages / f"{commit.decode()}.txt").write_bytes(message)
    return scan_secrets(messages, scratch, label=label) if any(messages.iterdir()) else True


def scan_history_markers(target, markers, revisions=ALL_REFS, label="history"):
    needles = [marker.encode("utf-8").lower() for marker in markers]
    command = ["git", "-C", target, "log", *revisions, "--full-history", "-m", "--no-color", "--no-ext-diff",
               "--no-textconv", "--format=%x1e%H%n%B", "-p"]
    commits = set()
    with subprocess.Popen(command, stdout=subprocess.PIPE) as process:
        commit = b""
        for line in process.stdout:
            if line.startswith(b"\x1e"):
                commit = line[1:].strip()
            elif commit:
                lower = line.lower()
                if any(needle in lower for needle in needles):
                    commits.add(commit)
        if process.wait():
            raise ValueError("Could not scan Git history for private markers")
    print(f"{label}: private markers in {len(commits)} commits", flush=True)
    for commit in sorted(commits) if revisions != ALL_REFS else ():
        print(f"  {commit.decode()[:12]}", file=sys.stderr)
    return not commits


def scan_tags(tags, scratch, markers):
    """The messages of annotated tags, which no commit scan reads. A commit has none; a blob or a tree is refused."""
    messages = scratch / "tags"
    messages.mkdir()
    clean = True
    for tag in tags:
        while git(ROOT, "cat-file", "-t", tag).strip() == b"tag":
            content = git(ROOT, "cat-file", "tag", tag)
            tag = git(ROOT, "rev-parse", tag).decode().strip()
            (messages / f"{tag}.txt").write_bytes(content)
            if any(marker.encode("utf-8").lower() in content.lower() for marker in markers):
                print(f"tags: private marker in {tag[:12]}", file=sys.stderr)
                clean = False
            tag = content.split(b"\n", 1)[0].removeprefix(b"object ").decode()
        if git(ROOT, "cat-file", "-t", tag).strip() != b"commit":
            raise ValueError(f"tags: {tag[:12]} is not a commit, and nothing here scans it")
    if any(messages.iterdir()):
        clean &= scan_secrets(messages, scratch, label="tags")
    return clean


def release_files(directory):
    root = directory.resolve()
    listed = set()
    for line in (root / "SHA256SUMS").read_text(encoding="utf-8").splitlines():
        match = re.fullmatch(r"([0-9a-f]{64})  (.+)", line)
        if not match:
            raise ValueError("Invalid line in SHA256SUMS")
        path = root / relative_path(match[2])
        if path in listed or path.resolve() != path or not path.is_file():
            raise ValueError(f"Unexpected release entry: {path.name}")
        with path.open("rb") as source:
            if hashlib.file_digest(source, "sha256").hexdigest() != match[1]:
                raise ValueError(f"SHA-256 mismatch: {path.name}")
        listed.add(path)
    files = sorted(path for path in root.iterdir() if path.suffix.lower() in RELEASE_FORMATS)
    if not files:
        raise ValueError("No public release artifacts found in release directory")
    if not set(files) <= listed:
        raise ValueError("SHA256SUMS must list every file intended for release")
    print(f"release: {len(listed)} checksums verified, {len(files)} public artifacts", flush=True)
    return files


ARCHIVE_SUFFIXES = (".zip", ".apk", ".aab", ".ipa")


def metadata_entries(archive, label):
    """Finder and AppleDouble files (`__MACOSX`, `._*`, `.DS_Store`) in an archive and in the archives inside it."""
    for entry in archive.infolist():
        name = f"{label}!{entry.filename}"
        path = PurePosixPath(entry.filename)
        if "__MACOSX" in path.parts or any(part.startswith("._") or part.lower() == ".ds_store" for part in path.parts):
            yield name
        elif not entry.is_dir() and path.suffix.lower() in ARCHIVE_SUFFIXES:
            try:
                with zipfile.ZipFile(io.BytesIO(archive.read(entry))) as nested:
                    yield from metadata_entries(nested, name)
            except zipfile.BadZipFile:
                pass


def check_release_metadata(files):
    bad = []
    for path in files:
        if path.suffix.lower() in ARCHIVE_SUFFIXES:
            with zipfile.ZipFile(path) as archive:
                bad.extend(metadata_entries(archive, path.name))
    for name in bad:
        print(f"Local macOS metadata entry found in {name}", file=sys.stderr)
    return not bad


def main():
    global ROOT
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--history", type=Path, help="also scan every ref in this Git mirror")
    parser.add_argument("--commits", action="append", default=[], metavar="REVISIONS",
                        help="also scan these commits of this repository, such as origin/main..HEAD (repeatable)")
    parser.add_argument("--tag", action="append", default=[], metavar="OBJECT",
                        help="also scan the message of this annotated tag (repeatable; it must lead to a commit)")
    parser.add_argument("--repository", type=Path, default=ROOT,
                        help="check this repository instead of the one the script is in")
    parser.add_argument("--release-dir", type=Path, help="also scan a release batch with SHA256SUMS")
    parser.add_argument("--require-local-config", action="store_true",
                        help="fail when Config/LiveTest.local.json or Config/Publication.local.txt is missing")
    args = parser.parse_args()
    ROOT = args.repository.resolve()
    for tool in TOOLS:
        if not shutil.which(tool):
            raise ValueError(f"{tool} is required for publication checks")
    markers, loaded, missing = local_markers(require_local_config=args.require_local_config)
    sources = ", ".join(loaded) if loaded else "home only"
    print(f"markers: {len(markers)} loaded ({sources})", flush=True)
    if missing:
        print(f"warning: local publication config missing: {', '.join(missing)}", file=sys.stderr)
    with tempfile.TemporaryDirectory(prefix="deskmelt-public-check-") as directory:
        scratch = Path(directory)
        source = scratch / "source"
        (scratch / "rules.toml").write_text("[extend]\nuseDefault = true\n")
        (scratch / "ignore").touch()
        marker_file = scratch / "markers"
        marker_file.write_text("\n".join(sorted(markers)), encoding="utf-8")
        export_source(source)
        clean = scan_paths([source], marker_file)
        clean &= scan_secrets(source, scratch)
        if args.history:
            mirror = args.history.resolve()
            clean &= scan_secrets(mirror, scratch, history=True)
            clean &= scan_commit_messages(mirror, scratch)
            clean &= scan_history_markers(mirror, markers)
        for number, commits in enumerate(args.commits, 1):
            revisions, label = tuple(commits.split()), f"commits-{number}"
            clean &= scan_secrets(ROOT, scratch, history=True, revisions=revisions, label=label)
            clean &= scan_commit_messages(ROOT, scratch, revisions, label)
            clean &= scan_history_markers(ROOT, markers, revisions, label)
        if args.tag:
            clean &= scan_tags(args.tag, scratch, markers)
        if args.release_dir:
            public_artifacts = release_files(args.release_dir)
            clean &= check_release_metadata(public_artifacts)
            clean &= scan_paths(public_artifacts, marker_file)
    print("Publication checks passed." if clean else "Publication checks failed.", flush=True)
    return 0 if clean else 1


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError, subprocess.SubprocessError, zipfile.BadZipFile) as error:
        print(f"Publication check stopped: {error}", file=sys.stderr)
        sys.exit(1)
