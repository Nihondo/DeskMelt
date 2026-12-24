#!/bin/zsh
# Writes THIRD_PARTY_NOTICES.md: the Rust crates linked into the Windows server (x86_64-pc-windows-gnu, normal
# dependencies only) with their versions, licenses and repositories, then the license texts found in their source
# packages (LICENSE*, COPYING*, UNLICENSE*, NOTICE*, in any case), each distinct text once with the crates it belongs
# to. A package without such a file takes the texts of another crate of the same repository; the windows-rs crates,
# which have none at all, get the MIT text. It fails for any other package without a text. MIT, BSD and Apache-2.0
# want the notice shipped with a binary, so rerun this when `Cargo.lock` changes. Sparkle, the updater inside the Mac apps,
# and WinSparkle, the one of the Windows apps, come last: scripts/licenses/Sparkle.txt is the LICENSE file of the version in
# project.yml, WinSparkle.txt the COPYING file of the version in build-windows-installer.sh and those of the libraries in
# its DLL (3rdparty/ and packages.config of its source); replace them with those versions.
# Usage: scripts/third-party-notices.sh
set -euo pipefail

root=${0:A:h:h}
cd "$root/Apps/DeskMeltRust"
export PATH=/opt/homebrew/opt/rustup/bin:$PATH
cargo metadata --format-version 1 --filter-platform x86_64-pc-windows-gnu --locked |
python3 -I -c '
import json, sys
meta = json.load(sys.stdin)
packages = {p["id"]: p for p in meta["packages"]}
roots = [p["id"] for p in meta["packages"] if p["name"] == "deskmelt-server-win"]
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
seen, stack = set(), list(roots)
while stack:
    current = stack.pop()
    if current in seen:
        continue
    seen.add(current)
    for dep in nodes[current]["deps"]:
        # Normal dependencies only: build scripts and dev-dependencies are not linked into the executable.
        if any(kind["kind"] is None for kind in dep["dep_kinds"]):
            stack.append(dep["pkg"])
import os
selected = sorted((p for pid, p in packages.items() if pid in seen and p["source"] is not None),
                  key=lambda p: (p["name"], p["version"]))
rows = [(p["name"], p["version"], p["license"] or "see the package", p.get("repository") or "") for p in selected]
print("# Third-party notices\n")
print("DeskMelt itself is under the MIT License (see LICENSE). The Windows server (`deskmelt-server.exe`) is built with")
print("the Rust crates below, each under the license shown. `unsafe-libopus` is a Rust translation of the Opus codec")
print("(BSD-3-Clause, Copyright Xiph.Org Foundation and contributors). `jpeg-encoder` is based in part on the work of the")
print("Independent JPEG Group (IJG).\n")
print("| Crate | Version | License | Repository |")
print("| --- | --- | --- | --- |")
for name, version, license, repo in rows:
    print("| " + name + " | " + version + " | " + license + " | " + repo + " |")
texts, without_file, files = {}, [], {}
prefixes = ("license", "copying", "unlicense", "notice")
for p in selected:
    folder = os.path.dirname(p["manifest_path"])
    # Any case: vigem-client ships `license.txt`.
    files[p["id"]] = sorted(os.path.join(folder, f) for f in os.listdir(folder)
                            if f.lower().startswith(prefixes) and os.path.isfile(os.path.join(folder, f)))
for p in selected:
    found = files[p["id"]]
    if not found:
        repository = (p.get("repository") or "").rstrip("/")
        if repository == "https://github.com/microsoft/windows-rs":
            without_file.append(p["name"] + " " + p["version"])
            continue
        # A package without a license file of its own (winapi-x86_64-pc-windows-gnu) comes under the texts of the
        # crate of the same repository that has them (winapi).
        found = sorted({f for other in selected if (other.get("repository") or "").rstrip("/") == repository
                        for f in files[other["id"]]})
        if not found:
            sys.exit("No license text for " + p["name"] + " " + p["version"])
    for path in found:
        text = open(path, encoding="utf-8", errors="replace").read().strip()
        texts.setdefault(text, []).append(p["name"] + " " + p["version"])
print("\n## License texts\n")
print("The texts shipped in the packages of the crates above. A crate with two licenses (`MIT OR Apache-2.0`) lists both.\n")
for text, owners in sorted(texts.items(), key=lambda item: item[1][0]):
    print("### " + ", ".join(owners) + "\n")
    print("```text\n" + text + "\n```\n")
if without_file:
    # The windows-rs crates carry no license file in their packages; the repository (microsoft/windows-rs) offers them
    # under the MIT License (or Apache-2.0), Copyright (c) Microsoft Corporation. The MIT text is reproduced here.
    print("### " + ", ".join(without_file) + "\n")
    print("These packages contain no license file; they are published from https://github.com/microsoft/windows-rs under")
    print("`MIT OR Apache-2.0`. Under the MIT License:\n")
    print("```text")
    print("MIT License\n\nCopyright (c) Microsoft Corporation.\n")
    print("Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated")
    print("documentation files (the \"Software\"), to deal in the Software without restriction, including without limitation")
    print("the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and")
    print("to permit persons to whom the Software is furnished to do so, subject to the following conditions:\n")
    print("The above copyright notice and this permission notice shall be included in all copies or substantial portions of")
    print("the Software.\n")
    print("THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO")
    print("THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE")
    print("AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,")
    print("TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE")
    print("SOFTWARE.")
    print("```")
' > "$root/THIRD_PARTY_NOTICES.md"
{
    print -r -- $'\n## Sparkle\n\nDeskMelt and DeskMelt Server for the Mac contain [Sparkle](https://github.com/sparkle-project/Sparkle).\n\n```text'
    cat "$root/scripts/licenses/Sparkle.txt"
    print -r -- $'\n```\n\n## WinSparkle\n\nDeskMelt and DeskMelt Server for Windows contain [WinSparkle](https://github.com/vslavik/winsparkle).\n\n```text'
    cat "$root/scripts/licenses/WinSparkle.txt"
    print -r -- $'\n```'
} >> "$root/THIRD_PARTY_NOTICES.md"
echo "Wrote $root/THIRD_PARTY_NOTICES.md"
