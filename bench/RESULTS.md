# Measurements

Version 0.1.0, 2026-12-29. One Mac with Apple silicon and 16 GB of memory, Node 22, Python 3.12.

## Is it right?

MuteBug tries many breaks in one test run. To check its answers, every break was also tried in a test run of its own.

| Project | Tests run with | Breaks | Same answer |
| --- | --- | --- | --- |
| defu | Vitest | 81 | 81 |
| destr | Vitest | 68 | 68 |
| ufo | Vitest | 106 | 106 |
| humanize | pytest | 54 | 54 |
| itsdangerous | pytest | 208 | 208 |
| tomli (one file) | pytest | 29 | 29 |
| django-taggit (one file) | pytest and Django | 83 | 83 |

On a private app, 14 results were repeated by editing the code by hand. 13 gave the same answer. The other one was caught by a test only half of the time, because of timing.

## How long does it take?

Real commits, middle of three rounds.

| Change | Time | Breaks |
| --- | --- | --- |
| ufo, small | 1.1s | 41 |
| ufo, large | 1.3s | 135 |
| defu | 0.5s | 37 |
| destr | 1.2s | 26 |

These are small libraries with quick tests.

**Where it is slow:** tests that take long. One small folder of a React app, with component tests, took 36 seconds.

## Repeat it

- Time: `python3 bench/speed.py <folder with the projects> <mutebug program>`
- Accuracy: run `mutebug --all <files> --json`, then again with `--separate`, and compare the results
