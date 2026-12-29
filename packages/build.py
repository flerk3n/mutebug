"""Turns the release downloads into one npm package and one Python wheel per system.

build.py <folder with the downloads> <folder for the packages>
"""

import base64
import hashlib
import json
import re
import shutil
import sys
import tarfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DOWNLOADS, OUT = Path(sys.argv[1]), Path(sys.argv[2])
VERSION = re.search(r'^version = "(.+)"', (ROOT / "Cargo.toml").read_text(), re.M)[1]
PAGE = "https://github.com/flerk3n/mutebug"
SITE = "https://mutebug.flerk3n.com"
ABOUT = "Finds the bugs your tests stay silent about"
WORDS = ["testing", "mutation-testing", "vitest", "jest", "pytest", "test-quality", "mcp"]
SYSTEMS = {
    "aarch64-apple-darwin": "macosx_11_0_arm64",
    "x86_64-apple-darwin": "macosx_11_0_x86_64",
    "aarch64-unknown-linux-musl": "manylinux2014_aarch64.musllinux_1_1_aarch64",
    "x86_64-unknown-linux-musl": "manylinux2014_x86_64.musllinux_1_1_x86_64",
    "x86_64-pc-windows-msvc": "win_amd64",
}

# Package sites don't know where the pictures and pages of this repository are
readme = (ROOT / "README.md").read_text("utf-8")
readme = re.sub(r"(\]\(|src=\"|srcset=\")(docs/images/)", rf"\1https://raw.githubusercontent.com/flerk3n/mutebug/v{VERSION}/\2", readme)
readme = re.sub(r"\]\((?!https?:|#)([^)]+)\)", rf"]({PAGE}/blob/v{VERSION}/\1)", readme)

shutil.rmtree(OUT, ignore_errors=True)
npm = OUT / "npm"
(npm / "programs").mkdir(parents=True)
notices = b""
programs = {}
for system in SYSTEMS:
    name = f"mutebug-{system}"
    if "windows" in system:
        with zipfile.ZipFile(DOWNLOADS / f"{name}.zip") as z:
            read = {Path(f.replace("\\", "/")).name: z.read(f) for f in z.namelist() if not f.endswith("/")}
    else:
        with tarfile.open(DOWNLOADS / f"{name}.tar.gz") as t:
            read = {Path(f.name).name: t.extractfile(f).read() for f in t if f.isfile()}
    file = "mutebug.exe" if "windows" in system else "mutebug"
    programs[system] = (file, read[file])
    notices = read["NOTICES.md"]
    folder = npm / "programs" / system
    folder.mkdir()
    (folder / file).write_bytes(read[file])
    (folder / file).chmod(0o755)

licence = (ROOT / "LICENSE.md").read_bytes()
shutil.copy(ROOT / "packages/mutebug.js", npm)
(npm / "mutebug.js").chmod(0o755)
(npm / "LICENSE.md").write_bytes(licence)
(npm / "NOTICES.md").write_bytes(notices)
(npm / "README.md").write_text(readme, "utf-8")
package = {
    "name": "mutebug",
    "version": VERSION,
    "description": ABOUT,
    "keywords": WORDS,
    "homepage": SITE,
    "bugs": f"{PAGE}/issues",
    "repository": {"type": "git", "url": f"git+{PAGE}.git"},
    "license": "FSL-1.1-ALv2",
    "author": "flerk3n",
    "bin": {"mutebug": "mutebug.js"},
    "files": ["mutebug.js", "programs", "NOTICES.md"],
    "engines": {"node": ">=18"},
}
(npm / "package.json").write_text(json.dumps(package, indent=2) + "\n")

about = f"""Metadata-Version: 2.4
Name: mutebug
Version: {VERSION}
Summary: {ABOUT}
Author: flerk3n
License-Expression: FSL-1.1-ALv2
License-File: LICENSE.md
License-File: NOTICES.md
Keywords: {",".join(WORDS)}
Project-URL: Homepage, {SITE}
Project-URL: Source, {PAGE}
Project-URL: Issues, {PAGE}/issues
Requires-Python: >=3.8
Description-Content-Type: text/markdown

{readme}"""
wheels = OUT / "wheels"
wheels.mkdir()
for system, tag in SYSTEMS.items():
    file, program = programs[system]
    info, data = f"mutebug-{VERSION}.dist-info", f"mutebug-{VERSION}.data"
    tags = "".join(f"Tag: py3-none-{t}\n" for t in tag.split("."))
    files = {
        f"{data}/scripts/{file}": program,
        f"{info}/licenses/LICENSE.md": licence,
        f"{info}/licenses/NOTICES.md": notices,
        f"{info}/METADATA": about.encode(),
        f"{info}/WHEEL": f"Wheel-Version: 1.0\nGenerator: mutebug\nRoot-Is-Purelib: false\n{tags}".encode(),
    }
    lines = []
    for path, content in files.items():
        code = base64.urlsafe_b64encode(hashlib.sha256(content).digest()).rstrip(b"=").decode()
        lines.append(f"{path},sha256={code},{len(content)}\n")
    files[f"{info}/RECORD"] = ("".join(lines) + f"{info}/RECORD,,\n").encode()
    with zipfile.ZipFile(wheels / f"mutebug-{VERSION}-py3-none-{tag}.whl", "w", zipfile.ZIP_DEFLATED) as z:
        for path, content in files.items():
            entry = zipfile.ZipInfo(path, (2026, 1, 1, 0, 0, 0))
            entry.external_attr = (0o100755 if "/scripts/" in path else 0o100644) << 16
            entry.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(entry, content)
print(f"mutebug {VERSION}: 1 npm package, {len(SYSTEMS)} wheels")
