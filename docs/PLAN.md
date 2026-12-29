# Plan

Current milestone: **Phase 6**

- [x] **Phase 0: Prototype and proof** (passed, see `bench/RESULTS.md`)
  - [x] Break changed lines in Vitest and pytest projects
  - [x] Check every answer against separate test runs on real projects
- [x] **Phase 1: Foundation**
  - [x] Setup detection: monorepos, Vitest projects, uv, Poetry, Pipenv, Conda, pytest-xdist and pytest-cov
  - [x] Helpful messages when tests can't start
  - [x] Stop cleanly, and remove temporary folders after a forced stop
  - [x] Automated tests and builds on Windows, macOS and Linux
- [x] **Phase 2: Accuracy and speed**
  - [x] Skip tests that can't notice a break, leave slow tests until last, run related test files first
  - [x] Jest 27 to 30, with JavaScript and TypeScript
  - [x] Search pattern (regex) breaks
  - [x] Fewer pointless warnings: one per line, most serious first, none about versions or type checking
  - [x] Spot MuteBug's own mistakes by rerunning failing tests on untouched code
- [x] **Phase 3: Results**
  - [x] Report that works offline, next to the code (`--open`, `--html FILE`), approved by the owner
  - [x] Terminal output with the changed spot marked, a reason and a test idea
  - [x] Live progress
- [x] **Phase 4: AI agents**
  - [x] `mutebug mcp`, one tool (`find_test_gaps`) that remembers the last call and says which gaps are closed
  - [x] Setup steps for Claude Code, Codex and Cursor in the README
  - [x] Only claims a different result where that is certain
- [x] **Phase 5: Pull requests**
  - [x] GitHub Action (`action.yml`) with one short comment that is kept up to date
  - [x] Tried on a real pull request; the label "try action" runs it again
  - [x] Can make the check fail, if the project wants that
- [ ] **Phase 6: Release** (current)
  - [x] Licence
  - [x] Tried on a real app
  - [x] Downloads for Windows, macOS and Linux, so nobody needs Rust; the action uses them
  - [x] README with pictures of a real run, and a benchmark of this version
  - [x] Public repository and first release
  - [ ] `npx mutebug` and `uvx mutebug` (needs the owner's npm and PyPI accounts)
- [ ] **Phase 7: Money.** MuteBug itself stays free, companies included (FSL). Paid extras, such as team features, come later
