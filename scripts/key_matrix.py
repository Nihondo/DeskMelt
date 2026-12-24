#!/usr/bin/env python3
"""The real-keyboard matrix (G-67): docs/ref/key-matrix.json (source of truth) -> docs/ref/key-matrix.md.

  python3 -I scripts/key_matrix.py check               validate the JSON (marks, machine ids, row ids) and print totals
  python3 -I scripts/key_matrix.py render [--out FILE] write the Markdown tables (default docs/ref/key-matrix.md)
  python3 -I scripts/key_matrix.py render --stdout     print instead
  python3 -I scripts/key_matrix.py merge RESULT.json   put a --matrix run's result (docs/tests/key-matrix/<machine>-<date>.json) into the JSON

A cell is three marks, one per layer: [OS delivered][client sent][server effect], from the legend in the JSON, with an
optional note (a footnote in the table). A machine without a cell is "？？？".
"""
import argparse
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
SOURCE = ROOT / "docs/ref/key-matrix.json"
DEFAULT_OUT = ROOT / "docs/ref/key-matrix.md"
UNKNOWN = "？？？"


def load(path=SOURCE):
    path = pathlib.Path(path)
    if not path.exists():
        # the data lives in the local docs (docs/ is git-ignored): a clean clone has none
        raise SystemExit(f"{path} not found: the key matrix data is kept in the local docs (git-ignored)")
    return json.loads(path.read_text(encoding="utf-8"))


def validate(data):
    """Returns a list of problems (empty when the file is consistent)."""
    problems = []
    marks = set(data["legend"])
    machines = {m["id"] for m in data["machines"]}
    seen = set()
    layers = len(data["layers"])
    for group in data["groups"]:
        for row in group["rows"]:
            rid = f"{group['id']}/{row['id']}"
            if row["id"] in seen:
                problems.append(f"{rid}: duplicate row id")
            seen.add(row["id"])
            for machine, cell in row.get("cells", {}).items():
                if machine not in machines:
                    problems.append(f"{rid}: unknown machine {machine!r}")
                cell_marks = cell[0]
                if len(cell_marks) != layers:
                    problems.append(f"{rid}/{machine}: {cell_marks!r} is not {layers} marks")
                for ch in cell_marks:
                    if ch not in marks:
                        problems.append(f"{rid}/{machine}: mark {ch!r} is not in the legend")
    return problems


def merge(data, machine, result):
    """Puts a matrix run's rows into `data` for `machine`: a measured layer (✔ ✗) replaces the old mark, ？ keeps it; the observed
    text becomes the note. Returns the ids of the rows that changed."""
    changed = []
    for group in data["groups"]:
        for row in group["rows"]:
            res = result["rows"].get(row["id"])
            if res is None:
                continue
            old = row.get("cells", {}).get(machine, [UNKNOWN])
            marks = merge_marks(old[0], res["cell"])
            note = old[1] if len(old) > 1 else ""
            observed = res.get("observed")
            if observed not in (None, "", []):
                base = re.sub(r"\s*\[\d{8} 観測:.*\]$", "", note)            # an earlier observation is replaced, other text stays
                note = f"{base} [{result['date']} 観測: {observed}]".strip()
            row.setdefault("cells", {})[machine] = [marks, note] if note else [marks]
            if marks != old[0] or note != (old[1] if len(old) > 1 else ""):
                changed.append(row["id"])
    return changed


def merge_marks(existing, new):
    old = existing if len(existing) == len(new) else "？" * len(new)
    return "".join(n if n != "？" else o for o, n in zip(old, new))


def counts(data):
    """{mark: number of layer-cells}, counting the unknown cells too."""
    totals = {}
    machines = [m["id"] for m in data["machines"]]
    for group in data["groups"]:
        for row in group["rows"]:
            for machine in machines:
                cell = row.get("cells", {}).get(machine, [UNKNOWN])
                for ch in cell[0]:
                    totals[ch] = totals.get(ch, 0) + 1
    return totals


def render(data):
    machines = data["machines"]
    out = [f"# {data['title']}", "", f"更新: {data['updated']}。{data['about']}", "",
           "**凡例**（セルは `OS 到達 / クライアント送出 / サーバー効果` の 3 文字）: " + "、".join(f"`{k}` {v}" for k, v in data["legend"].items()), ""]
    notes = []
    for group in data["groups"]:
        out += [f"## {group['title']}", ""]
        head = ["キー（JIS PC）", "キー（JIS Mac）", "HID", "Comet", "期待動作"] + [m["label"] for m in machines]
        out.append("| " + " | ".join(head) + " |")
        out.append("|" + "|".join(["---"] * len(head)) + "|")
        for row in group["rows"]:
            cells = []
            for m in machines:
                cell = row.get("cells", {}).get(m["id"], [UNKNOWN])
                text = cell[0]
                if len(cell) > 1 and cell[1]:
                    notes.append(f"{row['pc'] if row['pc'] != '—' else row['mac']}／{m['label']}: {cell[1]}")
                    text += f"[{len(notes)}]"
                cells.append(text)
            line = [row["pc"], row["mac"], f"`{row['hid']}`", row["comet"], row["expect"]] + cells
            out.append("| " + " | ".join(c.replace("|", "\\|") for c in line) + " |")
        out.append("")
    out += ["## 脚注", ""] + [f"{i}. {n}" for i, n in enumerate(notes, 1)] + [""]
    return "\n".join(out)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("command", choices=["check", "render", "merge"])
    ap.add_argument("result", nargs="?", help="merge: the result JSON of a --matrix run")
    ap.add_argument("--out", default=str(DEFAULT_OUT))
    ap.add_argument("--stdout", action="store_true")
    ap.add_argument("--source", default=str(SOURCE))
    args = ap.parse_args(argv)
    data = load(args.source)
    if args.command == "merge":
        if not args.result:
            ap.error("merge needs RESULT.json")
        result = json.loads(pathlib.Path(args.result).read_text(encoding="utf-8"))
        if result.get("context", {}).get("expectLayout", "jis") != "jis":
            # The table's expectation is a JIS keyboard's characters; a run against the US ones would turn ✗ into ✔ there.
            print("REFUSED: this run was measured with --expect-layout", result["context"]["expectLayout"], "(the table expects JIS)")
            return 1
        changed = merge(data, result["machine"], result)
        problems = validate(data)
        if problems:
            for p in problems:
                print("PROBLEM", p)
            return 1
        pathlib.Path(args.source).write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        print(f"merged {len(result['rows'])} rows for {result['machine']} ({len(changed)} changed): {', '.join(changed)}")
        return 0
    problems = validate(data)
    if args.command == "check" or problems:
        for p in problems:
            print("PROBLEM", p)
        if args.command == "check":
            print("totals:", " ".join(f"{k}={v}" for k, v in sorted(counts(data).items())))
        if problems:
            return 1
        return 0
    text = render(data)
    if args.stdout:
        print(text)
    else:
        pathlib.Path(args.out).write_text(text, encoding="utf-8")
        print(f"wrote {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
