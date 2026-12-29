"""Prints the licences of everything that is built into MuteBug. They ask to be shipped along."""

import json
import subprocess
import sys
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8", newline="\n")
run = ["cargo", "metadata", "--format-version", "1", "--locked"]
data = json.loads(subprocess.run(run, capture_output=True, check=True).stdout)
packages = {p["id"]: p for p in data["packages"]}
needs = {n["id"]: n["deps"] for n in data["resolve"]["nodes"]}

# Everything the program needs, on any system, but not what only its tests or build need
used, queue = set(), [data["resolve"]["root"]]
while queue:
    for dep in needs[queue.pop()]:
        if any(k["kind"] is None for k in dep["dep_kinds"]) and dep["pkg"] not in used:
            used.add(dep["pkg"])
            queue.append(dep["pkg"])

print("# Software that is part of MuteBug\n")
print("MuteBug also contains the Rust standard library (MIT or Apache 2.0, https://rust-lang.org),")
print("and on Linux the musl C library (MIT, https://musl.libc.org).")
MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software
and associated documentation files (the "Software"), to deal in the Software without restriction,
including without limitation the rights to use, copy, modify, merge, publish, distribute,
sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or
substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT
NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT
OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""

names = ("license", "licence", "copying", "copyright", "notice", "unlicense")
texts = {}  # the text -> what it belongs to, since many are the same
for p in sorted((packages[i] for i in used), key=lambda p: p["name"]):
    folder = Path(p["manifest_path"]).parent
    title = f"{p['name']} {p['version']}"
    print(f"\n- {title}: {p['license']}, {p['repository'] or ''}", end="")
    files = sorted(f for f in folder.rglob("*") if f.is_file() and f.name.lower().startswith(names))
    found = [f.read_text("utf-8", "replace").strip() for f in files]
    if not found:
        assert "MIT" in p["license"], f"{title} has no licence file"
        found = [f"Copyright (c) {', '.join(p['authors']) or 'the contributors of ' + title}\n\n{MIT}"]
    for text in found:
        texts.setdefault(text, []).append(title)
print()
for text, titles in texts.items():
    print(f"\n## {', '.join(dict.fromkeys(titles))}\n\n````text\n{text}\n````")
