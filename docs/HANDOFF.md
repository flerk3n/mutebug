# Handoff

Last updated: 2026-12-29

- **Done:** version 0.1.0 can be downloaded for five kinds of computers. Tried in the real Claude Code (5 gaps found and closed), with a React app (bulletproof-react) and a Django project (django-taggit). Memory use and leftover processes fixed. The name looked free on npm, PyPI, crates.io, Homebrew and GitHub.
- **Half-finished:** nothing.
- **Next:** `npx mutebug` and `uvx mutebug`. Then signing for macOS, and faster checks of component tests.
- **Known problems:**
  - A test that only sometimes catches a break, because of timing, can give a different answer each run.
  - Breaks that only a slow test (over half a second) can decide need a run each. One 6-second test made up most of the time on the owner's app.
  - The Mac programs aren't signed, so macOS blocks them after a download with a browser.
  - A break that no test catches still needs one full pass over the slow tests that touch it. On radix3 (3,900 tests, 17s alone), 24 breaks take about 40s.
  - Jest older than 27, `react-scripts test`, Mocha and others aren't supported; MuteBug says so.
  - In Jest, code loaded by `setupFiles` (not `setupFilesAfterEnv`) runs unbroken.
  - A flaky test can make a break look caught.
  - A hard kill leaves one temporary folder named `mutebug-*`. The next run removes it once it is a day old.
  - `node_modules/.mutebug/` stays in JavaScript projects. It holds only helper files.
  - Poetry, Pipenv and Conda detection was written but not tried with the real tools.
  - Not tried yet: Django with PostgreSQL, Next.js, Codex.
  - Component tests are slow: one small folder of a React app took 36 seconds.
- **Useful:** `MUTEBUG_KEEP=1` keeps the working folder; `--separate` is the slow, sure way.
