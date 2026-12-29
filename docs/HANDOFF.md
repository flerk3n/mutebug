# Handoff

Last updated: 2026-12-29

- **Done:** 0.1.1 is public on GitHub, npm and PyPI. `npx mutebug`, `uvx mutebug`, the downloads and the action were all tried from the internet.
- **Website:** https://mutebug.flerk3n.com, in the private repository `flerk3n/mutebug-site`.
- **Half-finished:** nothing.
- **Next:** hear from the first users. Then faster checks of component tests, and signing for macOS.
- **To release:** raise the version in `Cargo.toml`, add it to `CHANGELOG.md`, and update the version of the action in `README.md`. Merge, push the tag, check the draft release, and publish it. PyPI follows by itself.
- **npm, once:** right before the next release, the owner adds a trusted publisher in the package's settings on npm (GitHub Actions, `flerk3n/mutebug`, `publish.yml`, allowed to `npm publish`). It expires if nothing is published within 2 days. Then set the repository variable `NPM_READY` to `true`.
- **If GitHub has no Mac free:** set the repository variable `MAC` to `macos-15-intel`, and try the Apple silicon version by hand.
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
