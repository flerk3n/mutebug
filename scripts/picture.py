"""Turns coloured terminal output into a picture: CLICOLOR_FORCE=1 mutebug | python3 scripts/picture.py > x.svg"""

import html
import re
import sys

WIDE, HIGH, EDGE = 8.43, 21, 24  # one character, one line, the space around it
COLOURS = {"35": "p", "33": "y", "32": "g", "36": "c", "1": "b", "2": "d"}

lines = sys.stdin.read().strip("\n").split("\n")
columns = max(len(re.sub(r"\x1b\[\d*m", "", line)) for line in lines)
rows, on = [], set()
for n, line in enumerate(lines):
    spans, at = [], 0
    for part in re.split(r"(\x1b\[\d*m)", line):
        if code := re.fullmatch(r"\x1b\[(\d*)m", part):
            on = set() if code[1] in ("", "0") else on | {COLOURS[code[1]]}
        elif part:
            # A fixed length keeps columns in place, whatever font the reader has
            style = f' class="{" ".join(sorted(on))}"' if on else ""
            x, long = EDGE + at * WIDE, len(part) * WIDE
            spans.append(f'<tspan x="{x:.1f}" textLength="{long:.1f}"{style}>{html.escape(part)}</tspan>')
            at += len(part)
    rows.append(f'<text y="{EDGE + 14 + n * HIGH}">{"".join(spans)}</text>')
w, h = round(columns * WIDE + 2 * EDGE), len(lines) * HIGH + 2 * EDGE
said = html.escape(re.sub(r"\x1b\[\d*m", "", "\n".join(lines)))
print(f"""<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" role="img">
<title>MuteBug in a terminal</title>
<desc>{said}</desc>
<style>
text {{ font: 14px ui-monospace, "SF Mono", "Cascadia Code", Consolas, "Liberation Mono", monospace; white-space: pre; fill: #1d2430 }}
rect {{ fill: #f3f4f1; stroke: #dcdfda }}
.b {{ font-weight: 700 }} .d {{ fill: #5b6472 }} .p {{ fill: #b8124f }} .y {{ fill: #8a5a00 }} .g {{ fill: #1f6b5c }} .c {{ fill: #3b4fa8 }}
@media (prefers-color-scheme: dark) {{
  text {{ fill: #e4e7ea }} rect {{ fill: #1c1f25; stroke: #3a3f49 }}
  .d {{ fill: #a3abb8 }} .p {{ fill: #ff86ad }} .y {{ fill: #e5b45a }} .g {{ fill: #7ccab7 }} .c {{ fill: #a9b8ff }}
}}
</style>
<rect x=".5" y=".5" width="{w - 1}" height="{h - 1}" rx="10"/>
{chr(10).join(rows)}
</svg>""")
