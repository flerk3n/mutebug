# MuteBug

Command-line tool that finds bugs your tests stay silent about. It breaks only the lines you changed, one small way at a time, and reports the breaks no test noticed.

**Status:** Phase 6, release. See `docs/HANDOFF.md`.

## Read first
- `docs/HANDOFF.md`: where the last session stopped and what is next
- `docs/PLAN.md`: roadmap and current milestone
- `docs/DECISIONS.md`: choices already made; don't reopen them without new evidence

## Stack
- Rust program, `tree-sitter` to read JavaScript, TypeScript and Python
- Small helpers in JavaScript (Vitest, Jest) and Python (pytest), embedded in the program

## Run, test, lint
- Run: `cargo run --release -- --help`
- Test: `cargo test` (end-to-end tests need `uv` and `npm`)
- Other systems: add the label "all systems" to a pull request, once per phase
- Downloads: the label "try release" builds them; a tag such as `v0.1.0` also makes a draft release, and publishing that starts `publish.yml`
- Lint: `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings`

## Folders
- `src/`: the Rust program
- `report/template.html`: the report, filled in by `src/results.rs`
- `helpers/`: code that runs inside Vitest, Jest and pytest; `core.cjs` is shared by the first two
- `tests/`: end-to-end tests and small sample projects
- `action.yml`: the GitHub Action; the label "try action" tests it on a sample
- `bench/`: measurements and the script for the times
- `packages/`: makes the npm package and the Python wheels from the downloads
- `scripts/`: licence notices for the downloads, and the terminal picture in the README
- `docs/`: the living documents above

## Rules
- Never edit the user's source files. Broken versions exist only in memory.
- Never send code or usage data over the network.
- A surviving break is a hint, not proof of a bug. Say so in plain words.
- Never hide a failure: tests that fail before anything is broken are left out and named in the result.
- With nothing broken, the changed code must behave exactly like the original.
- Fast answers must match `--separate`. Check this after any change to `helpers/` or `src/run.rs`.
- All wording about results lives in `src/results.rs`, so every output says the same.
- Go easy on the user's computer: test one thing at a time, watch the memory, and leave no process behind. Run the full suite on GitHub.
- Must work on Windows, macOS and Linux.
- New dependencies need a permissive licence (MIT, Apache 2.0, BSD, MPL).
- One agent works at a time. Use a branch per phase; tests and lint must pass before merging.
- Overwrite `docs/HANDOFF.md` at the end of every session.
