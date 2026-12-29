#!/usr/bin/env node
// Starts the MuteBug program that fits this computer. Everything else happens in there.
const { spawn } = require('node:child_process')
const { chmodSync } = require('node:fs')
const path = require('node:path')

const PROGRAMS = {
  'darwin arm64': 'aarch64-apple-darwin/mutebug',
  'darwin x64': 'x86_64-apple-darwin/mutebug',
  'linux arm64': 'aarch64-unknown-linux-musl/mutebug',
  'linux x64': 'x86_64-unknown-linux-musl/mutebug',
  // Windows on ARM can run programs made for x64
  'win32 arm64': 'x86_64-pc-windows-msvc/mutebug.exe',
  'win32 x64': 'x86_64-pc-windows-msvc/mutebug.exe',
}
const name = PROGRAMS[`${process.platform} ${process.arch}`]
if (!name) {
  console.error(`mutebug: there is no version for ${process.platform} ${process.arch} yet`)
  process.exit(2)
}
const program = path.join(__dirname, 'programs', name)
try {
  if (process.platform !== 'win32') chmodSync(program, 0o755)
} catch {
  // Installed by someone else, who then also made it runnable
}

const child = spawn(program, process.argv.slice(2), { stdio: 'inherit' })
// Ctrl+C reaches both. MuteBug cleans up first, and this waits for it
process.on('SIGINT', () => {})
for (const signal of ['SIGTERM', 'SIGHUP']) process.on(signal, () => child.kill(signal))
child.on('error', (e) => {
  console.error(`mutebug: could not start: ${e.message}`)
  process.exit(2)
})
child.on('exit', (code) => process.exit(code ?? 2))
