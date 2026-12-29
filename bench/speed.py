"""Times MuteBug on real changes, one at a time: speed.py <folder with the projects> <mutebug program>

The projects are plain clones of the open source libraries, with their packages installed.
"""

import json
import os
import statistics
import subprocess
import sys
import time

# name: (folder, commit before the change)
CHANGES = {
    "ufo, small": ("ufo", "4d024df~1"),
    "ufo, large": ("ufo", "66c24d2~1"),
    "defu": ("defu", "4111333~1"),
    "destr": ("destr", "32f00ed~1"),
}
ROOT, PROGRAM = (os.path.abspath(p) for p in sys.argv[1:3])

for name, (folder, before) in CHANGES.items():
    times = []
    for _ in range(3):
        start = time.monotonic()
        cmd = [PROGRAM, "--base", before, "--json", "src"]
        run = subprocess.run(cmd, cwd=os.path.join(ROOT, folder), capture_output=True, text=True)
        times.append(time.monotonic() - start)
        if run.returncode == 2:
            sys.exit(f"{name}: {run.stderr}")
    found = json.loads(run.stdout)["findings"]
    print(f"{name}: {statistics.median(times):.1f}s, {len(found)} breaks", flush=True)
