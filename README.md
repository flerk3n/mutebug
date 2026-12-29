# MuteBug

Finds the bugs your tests stay silent about. [Try it in your browser](https://mutebug.flerk3n.com)

MuteBug breaks the lines you changed, one small way at a time, and runs your tests. If they all still pass, it tells you: a real bug there would go unnoticed too.

![MuteBug in a terminal: 5 of 14 breaks went unnoticed. It shows each line, what was changed, and how a test could catch it.](docs/images/terminal.svg)

All three tests of this shop pass. But if someone broke the rule that express orders never ship free, nobody would find out before the customers do.

- Works with **Vitest** (2 or newer), **Jest** (27 or newer) and **pytest**, on Windows, macOS and Linux
- No setup, no account, and your code never leaves your computer
- Your source files are never edited; your tests get a broken copy while they run
- Small changes take seconds, because many breaks share one test run ([measured](bench/RESULTS.md))

## Try it

In a project with changes that aren't on your main branch yet:

```sh
npx mutebug        # if you have Node, for Vitest and Jest
uvx mutebug        # if you have uv, for pytest
```

Both download MuteBug and run it, without installing anything for good. They run the same program, so either one works for every kind of project.

## Install

To have the short command `mutebug` everywhere, choose one:

```sh
npm install --global mutebug
uv tool install mutebug
pipx install mutebug
```

There are also [downloads](https://github.com/flerk3n/mutebug/releases/latest) that need neither Node nor Python to install. On a Mac, the first start of a download may be blocked, because the program isn't signed by Apple yet. `xattr -d com.apple.quarantine mutebug` allows it.

## Use it

MuteBug is a command you type in a terminal, inside your project:

```sh
mutebug            # show the results here
mutebug --open     # show them in your browser, next to your code
```

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/report-dark.png">
  <img src="docs/images/report-light.png" alt="The report in a browser: a list of what no test noticed, and the code with the break shown in place">
</picture>

| Option | What it does |
| --- | --- |
| `mutebug src/cart.ts` | Only look at these files or folders |
| `--base main` | Compare with another commit or branch |
| `--all src/cart.ts` | Check whole files, not only changed lines |
| `--at-once 4` | Do more test runs at the same time. Faster, but takes more memory |
| `--html report.html` | Save the report |
| `--json` | Print the results for other programs |

It ends with 0 if your tests noticed everything, 1 if something went unnoticed, and 2 if it could not run.

## Use it with an AI agent

Your agent can ask MuteBug what its tests miss, improve them, and check again.

[Install](#install) MuteBug first, so that the agent can start it.

- **Claude Code:** `claude mcp add mutebug -- mutebug mcp`
- **Codex:** `codex mcp add mutebug -- mutebug mcp`
- **Cursor:** add this to `~/.cursor/mcp.json`:

```json
{ "mcpServers": { "mutebug": { "command": "mutebug", "args": ["mcp"] } } }
```

Then ask: "Use MuteBug to check my changes and improve the tests."

## Use it on pull requests

MuteBug can comment on a pull request with the few results that matter, and keeps that one comment up to date.

```yaml
# .github/workflows/mutebug.yml
name: MuteBug
on: pull_request
permissions:
  contents: read
  pull-requests: write
jobs:
  mutebug:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      # Install your project here, as for running its tests
      - run: npm ci
      - uses: flerk3n/mutebug@v0.1.1
```

| Setting | What it does |
| --- | --- |
| `directory` | Folder to look at, if the repository holds several projects |
| `fail-on` | `never` (normal), `weak-check` or `any`: when the check should fail |
| `comment` | `false` to only write a summary of the run |
| `base`, `python` | As `--base` and `--python` above |

On pull requests from forks, GitHub doesn't allow comments. The result is then in the summary of the run. Don't switch to `pull_request_target` to get around that: it would run a stranger's code with your permissions.

## What the results mean

- **Weak check:** tests got a different result and still passed. They should check more.
- **Missing case:** tests run the code, but none tries a case where the change matters.
- **Not noticed:** every test still passed, and MuteBug can't tell which of the two it is, or the rest of a condition may have hidden the difference.
- **Not tested:** no test runs this code at all.

Not every result is a problem. Some changes make no real difference, and no test can catch those.

## Good to know

- MuteBug runs your tests several times. Tests that write to a real database or service will do that several times too.
- To spare your memory, it does at most two test runs at once, and one for Python, where tests often share a database.
- Tests that take long make it slow. Each break that only a slow test can decide needs a test run of its own.
- It checks unit tests. It can't see what browser tests, such as Playwright's, cover.
- A test that only sometimes catches a break, because of timing, can give a different result each time.

## Licence

[FSL-1.1-ALv2](LICENSE.md). You can use, read and change MuteBug for free, also inside a company. You can't use it to offer a competing product. Two years after its release, each version becomes available under Apache 2.0.
