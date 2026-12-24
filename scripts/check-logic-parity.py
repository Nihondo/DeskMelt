#!/usr/bin/env python3
"""Checks that logic implemented in more than one language stays registered and tested together.

DeskMelt keeps Swift (Mac server, Mac and iPad clients), Rust (Windows server, Windows and Android clients) and Kotlin
(Android UI) implementations of the same OS-independent rules. Each such pair is an entry of
`Packages/DeskMeltKit/Tests/Fixtures/parity.json`, and every file of an entry carries a `parity: <ID>` comment next to
the symbol. This script checks:

  * every listed file exists, contains its symbol and the `parity: <ID>` marker;
  * no source file carries a marker for an unknown ID, or for an ID whose entry does not list that file;
  * an entry with status "fixture" names fixtures that exist; other statuses give a reason;
  * with `--diff <rev-range>`: a commit that changes one language's side of an entry without the others is reported, with
    or without its fixture (the other side reads the same fixture and must follow), because the rule is "Swift, Rust and
    the fixture change in the same commit". An entry whose fixture is a table Swift writes (`"generatedBy": "swift"`,
    `DM_UPDATE_FIXTURES=1`) may change Swift and the fixture alone: Rust reads the table. A fixture changed without any
    side is reported unless another entry that shares it had a side changed in the same commit.

Exit status: 0 when consistent (warnings from `--diff` do not fail unless `--strict`), 1 on errors.
The rules and the reasons are explained in `docs/ref/logic-parity.md` (local) and in CLAUDE.md.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path

REGISTRY = Path("Packages/DeskMeltKit/Tests/Fixtures/parity.json")
FIXTURES = Path("Packages/DeskMeltKit/Tests/Fixtures")
SOURCE_ROOTS = (Path("Apps"), Path("Packages"))
SOURCE_SUFFIXES = {".swift", ".rs", ".kt"}
LANGUAGES = ("swift", "rust", "kotlin")
STATUSES = {"fixture", "untested", "intended"}
MARKER = re.compile(r"\bparity:\s*(P-[a-z0-9][a-z0-9-]*)")
ID_PATTERN = re.compile(r"^P-[a-z0-9][a-z0-9-]*$")
SKIPPED_DIRS = {"build", "target", ".build", "DerivedData", "node_modules", ".gradle"}


@dataclass
class Entry:
    id: str
    status: str
    sides: dict[str, list[dict[str, str]]]
    fixtures: list[str] = field(default_factory=list)
    reason: str = ""
    generated_by: str = ""

    def files(self) -> set[str]:
        return {item["path"] for items in self.sides.values() for item in items}

    def side_of(self, path: str) -> str | None:
        for language, items in self.sides.items():
            if any(item["path"] == path for item in items):
                return language
        return None


def load_registry(root: Path) -> tuple[list[Entry], list[str]]:
    """The entries of the registry, and the problems with its shape."""
    errors: list[str] = []
    try:
        data = json.loads((root / REGISTRY).read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        return [], [f"{REGISTRY}: cannot read: {error}"]
    entries: list[Entry] = []
    seen: set[str] = set()
    for raw in data.get("entries", []):
        entry_id = raw.get("id", "")
        if not ID_PATTERN.match(entry_id):
            errors.append(f"{REGISTRY}: bad id {entry_id!r}")
            continue
        if entry_id in seen:
            errors.append(f"{REGISTRY}: duplicate id {entry_id}")
        seen.add(entry_id)
        sides = {language: raw.get(language, []) for language in LANGUAGES if raw.get(language)}
        is_valid = True
        for language, items in sides.items():
            if not isinstance(items, list) or not all(
                    isinstance(item, dict) and item.get("path") and item.get("symbol") for item in items):
                errors.append(f"{entry_id}: each {language} item needs path and symbol")
                is_valid = False
        if len(sides) < 2:
            errors.append(f"{entry_id}: needs at least two languages")
        status = raw.get("status", "")
        if status not in STATUSES:
            errors.append(f"{entry_id}: status must be one of {sorted(STATUSES)}")
        generated_by = raw.get("generatedBy", "")
        if generated_by and generated_by not in LANGUAGES:
            errors.append(f"{entry_id}: generatedBy must be one of {list(LANGUAGES)}")
        if not is_valid:
            continue  # an entry that cannot be read is reported, not checked further
        entries.append(Entry(entry_id, status, sides, raw.get("fixtures", []), raw.get("reason", ""), generated_by))
    return entries, errors


def check_entries(root: Path, entries: list[Entry]) -> list[str]:
    errors: list[str] = []
    for entry in entries:
        for items in entry.sides.values():
            for item in items:
                path = root / item["path"]
                if not path.is_file():
                    errors.append(f"{entry.id}: missing file {item['path']}")
                    continue
                text = path.read_text(encoding="utf-8", errors="replace")
                code = MARKER.sub("", text)  # the marker itself must not count as the symbol
                if not re.search(rf"\b{re.escape(item['symbol'])}\b", code):
                    errors.append(f"{entry.id}: symbol {item['symbol']!r} not found in {item['path']}")
                if entry.id not in MARKER.findall(text):
                    errors.append(f"{entry.id}: no 'parity: {entry.id}' marker in {item['path']}")
        if entry.status == "fixture":
            if not entry.fixtures:
                errors.append(f"{entry.id}: status fixture needs fixtures")
            for fixture in entry.fixtures:
                if not (root / FIXTURES / fixture).exists():
                    errors.append(f"{entry.id}: missing fixture {FIXTURES / fixture}")
        elif not entry.reason.strip():
            errors.append(f"{entry.id}: status {entry.status} needs a reason")
    return errors


def source_files(root: Path):
    for base in SOURCE_ROOTS:
        for path in (root / base).rglob("*"):
            # Only the parts below the repository: a folder above it named like a build folder must not hide everything.
            if path.suffix in SOURCE_SUFFIXES and path.is_file() and not SKIPPED_DIRS.intersection(path.relative_to(root).parts):
                yield path


def check_markers(root: Path, entries: list[Entry]) -> list[str]:
    """Markers must point at a known entry that lists the file."""
    by_id = {entry.id: entry for entry in entries}
    errors: list[str] = []
    for path in source_files(root):
        text = path.read_text(encoding="utf-8", errors="replace")
        relative = path.relative_to(root).as_posix()
        for marker in set(MARKER.findall(text)):
            entry = by_id.get(marker)
            if entry is None:
                errors.append(f"{relative}: marker for unknown entry {marker}")
            elif relative not in entry.files():
                errors.append(f"{relative}: marker {marker}, but the entry does not list this file")
    return errors


def commits_in(root: Path, rev_range: str) -> list[tuple[str, str, set[str]]]:
    """(hash, subject, changed files) of each commit in the range, oldest first."""
    output = subprocess.run(
        ["git", "log", "--reverse", "--no-renames", "--name-only", "--format=%x00%H%x09%s", rev_range],
        cwd=root, check=True, capture_output=True, text=True,
    ).stdout
    commits = []
    for chunk in output.split("\x00")[1:]:
        lines = chunk.strip("\n").split("\n")
        commit, _, subject = lines[0].partition("\t")
        commits.append((commit, subject, {line for line in lines[1:] if line}))
    return commits


def touches_fixture(path: str, fixture: str) -> bool:
    """Whether a changed path is the fixture (a file) or inside it (a folder)."""
    base = f"{FIXTURES.as_posix()}/{fixture}".rstrip("/")
    return path == base or path.startswith(base + "/")


def one_sided_changes(entries: list[Entry], commits: list[tuple[str, str, set[str]]]) -> list[str]:
    warnings: list[str] = []
    for commit, subject, changed in commits:
        touched_by_entry = {entry.id: {entry.side_of(path) for path in changed} - {None} for entry in entries}
        for entry in entries:
            touched = touched_by_entry[entry.id]
            fixture_touched = any(touches_fixture(path, fixture) for path in changed for fixture in entry.fixtures)
            if entry.status == "intended":
                continue
            if touched and touched != set(entry.sides):
                # A table one side writes for the other to read changes with that side alone.
                if fixture_touched and entry.generated_by and touched == {entry.generated_by}:
                    continue
                missing = ", ".join(sorted(set(entry.sides) - touched))
                with_fixture = " and its fixture" if fixture_touched else ""
                warnings.append(f"{commit[:9]} {subject!r}: {entry.id} changed in {', '.join(sorted(touched))}{with_fixture} "
                                f"but not in {missing}")
            elif fixture_touched and not touched:
                # A fixture several entries share changes with the entry that needed it.
                shared_fixtures = {fixture for fixture in entry.fixtures if any(touches_fixture(path, fixture) for path in changed)}
                partner_changed = any(
                    touched_by_entry[other.id] for other in entries
                    if other.id != entry.id and shared_fixtures.intersection(other.fixtures))
                if not partner_changed:
                    warnings.append(f"{commit[:9]} {subject!r}: {entry.id} fixture changed without either side")
    return warnings


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    parser.add_argument("--diff", metavar="REV_RANGE", help="report one-sided changes in these commits")
    parser.add_argument("--strict", action="store_true", help="fail on --diff warnings too")
    args = parser.parse_args(argv)

    entries, errors = load_registry(args.root)
    errors += check_entries(args.root, entries)
    errors += check_markers(args.root, entries)
    warnings = one_sided_changes(entries, commits_in(args.root, args.diff)) if args.diff else []

    for error in errors:
        print(f"error: {error}")
    for warning in warnings:
        print(f"warning: {warning}")
    print(f"{len(entries)} entries, {len(errors)} errors, {len(warnings)} warnings")
    return 1 if errors or (args.strict and warnings) else 0


if __name__ == "__main__":
    sys.exit(main())
