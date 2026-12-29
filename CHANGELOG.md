# Changelog

## 0.1.1

- `npx mutebug` and `uvx mutebug` run it without installing anything first
- Started with `uvx` or `pipx`, it finds a pytest that is installed on the computer itself

## 0.1.0

The first release.

- Breaks only the lines you changed, one small way at a time, and shows what no test noticed
- Works with Vitest 2 or newer, Jest 27 or newer, and pytest, on Windows, macOS and Linux
- Results in the terminal, in the browser and as JSON
- At most two test runs at once, so it stays light on memory; `--at-once` changes that
- `mutebug mcp` for AI agents
- A GitHub Action that comments on pull requests
