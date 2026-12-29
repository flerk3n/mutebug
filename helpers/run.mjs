// Starts the project's own Vitest with its own config, plus MuteBug's runner.
import { createVitest } from 'vitest/node'
import stopAll from './stop.cjs'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

// MuteBug holds the other end open, so this ends when MuteBug itself was stopped
process.stdin.on('end', stopAll).on('error', stopAll).resume()

const job = JSON.parse(fs.readFileSync(process.env.MUTEBUG_JOB, 'utf8'))
const runner = path.join(path.dirname(fileURLToPath(import.meta.url)), 'runner.mjs')
const errors = []

// Some projects save processed files for the next run. Broken code must never be saved,
// and code saved by an earlier run must never be used here.
const neverSave = { fsModuleCache: false, experimental: { fsModuleCache: false } }
const vitest = await createVitest('test', {
  root: process.cwd(),
  watch: false,
  runner,
  reporters: [{}],
  bail: job.active ? 1 : 0,
  coverage: { enabled: false },
  typecheck: { enabled: false },
  // Only test files that import the changed code, unless told otherwise
  ...(job.related && { related: Object.keys(job.files) }),
  ...neverSave,
})

// Hands out the broken code instead of the file on disk. Vitest can run several projects at
// once, each with its own way of loading files, so every one of them needs this.
const same = (p) => (process.platform === 'win32' ? p.toLowerCase() : p)
const files = new Map(Object.entries(job.files).map(([k, v]) => [same(k), v]))
const serve = (container) => {
  if (!container || container.mutebug) return
  const load = container.load.bind(container)
  container.mutebug = true
  container.load = async (id, ...rest) => {
    const file = files.get(same(id.split('?')[0]))
    return file ? { code: fs.readFileSync(file, 'utf8'), map: null } : load(id, ...rest)
  }
}
for (const project of new Set([...vitest.projects, vitest.getRootProject?.()])) {
  if (!project) continue
  const { config } = project
  const vite = project.vite ?? project.server // the older name, in Vitest 2
  config.runner = runner
  config.fsModuleCache = false
  config.experimental = { ...config.experimental, fsModuleCache: false }
  for (const e of Object.values(vite.environments ?? {})) serve(e.pluginContainer)
  // Newer versions build this one from the containers above
  if (!vite.environments) serve(vite.pluginContainer)
}

// Every process takes memory, so there may be fewer than the project allows, but never more
const allowed = vitest.config.maxWorkers
for (const config of new Set([vitest.config, ...vitest.projects.map((p) => p.config)])) {
  const lower = (from, most, least) => {
    if (!from) return
    from[most] = Math.min(typeof from[most] === 'number' ? from[most] : Infinity, job.workers)
    // Without this, Vitest 2 and 3 want at least as many as there are cores
    from[least] = Math.min(typeof from[least] === 'number' ? from[least] : 1, from[most])
  }
  lower(config, 'maxWorkers', 'minWorkers')
  // Vitest 2 and 3 have a limit for each kind of process too
  if (config.poolOptions?.forks?.maxForks) lower(config.poolOptions.forks, 'maxForks', 'minForks')
  if (config.poolOptions?.threads?.maxThreads)
    lower(config.poolOptions.threads, 'maxThreads', 'minThreads')
}
const workers = typeof allowed === 'number' ? allowed : undefined

try {
  await vitest.start(job.tests)
} catch (e) {
  // Vitest says so by throwing when no test files were found
  errors.push(String(e?.message ?? e))
}
let ran = 0
let failed = 0
const count = (t) => {
  if (t.type === 'suite') t.tasks.forEach(count)
  else if (t.result?.state === 'pass') ran++
  else if (t.result?.state === 'fail') (ran++, failed++)
}
for (const f of vitest.state.getFiles()) {
  f.tasks.forEach(count)
  if (f.result?.state === 'fail' && !f.tasks.some((t) => t.result?.state === 'fail'))
    errors.push(`${f.name}: ${f.result.errors?.[0]?.message ?? 'could not be loaded'}`)
}
for (const e of vitest.state.getUnhandledErrors()) errors.push(String(e?.message ?? e))
fs.writeFileSync(path.join(job.out, 'done.json'), JSON.stringify({ ran, failed, errors, workers }))
process.exit(0)
