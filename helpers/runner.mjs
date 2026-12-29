// Runs inside Vitest. Repeats each test once per break it touches, in the same session.
import * as vitest from 'vitest'
import { createRequire } from 'node:module'
import path from 'node:path'

const core = createRequire(import.meta.url)('./core.cjs')
const legacy = 'vitest/runners'
const Base = vitest.TestRunner ?? (await import(/* @vite-ignore */ legacy)).VitestTestRunner
const suite = 'vitest/suite'
const getFn = Base.getTestFn ?? (await import(/* @vite-ignore */ suite)).getFn
globalThis.__mb__ = core.mb

const nameOf = (t) => {
  const parts = [t.name]
  for (let s = t.suite; s && s !== t.file; s = s.suite) if (s.name) parts.unshift(s.name)
  const project = t.file.projectName ? `[${t.file.projectName}] ` : ''
  return `${project}${path.relative(core.job.dir, t.file.filepath)} > ${parts.join(' > ')}`
}

// Vitest compares its repeat counter with `test.repeats` before every round. This object
// answers that question itself, so the number of rounds can depend on what the test touched.
class Repeats {
  constructor(test) {
    this.test = test
    this.rounds = new core.Rounds()
    this.more = true
  }
  valueOf() {
    if (this.rounds.ran) {
      const r = this.test.result
      this.first ??= { state: r.state, errors: r.errors }
      this.more = this.rounds.finish(r.state === 'fail')
      if (this.more) {
        r.state = 'run'
        r.errors = undefined
      }
    }
    return this.more ? Infinity : -1
  }
}

export default class MuteBugRunner extends Base {
  async onBeforeRunTask(test) {
    if (core.leftOut(nameOf(test), test.file.filepath)) test.mode = 'skip'
    await super.onBeforeRunTask?.(test)
    if (core.single) return
    const simple = !test.concurrent && !test.fails && !test.repeats && !test.retry
    if (test.type === 'test' && test.mode === 'run' && simple) {
      this.repeats = new Repeats(test)
      test.repeats = this.repeats
    }
  }
  async onBeforeTryTask(test, options) {
    await super.onBeforeTryTask?.(test, options)
    if (this.repeats?.test === test) this.repeats.rounds.start()
  }
  async runTask(test) {
    const run = () => (super.runTask ? super.runTask(test) : getFn(test)())
    const rounds = this.repeats?.test === test ? this.repeats.rounds : undefined
    const limit = rounds?.trying ? rounds.patience() : core.limitFor(nameOf(test))
    return limit ? core.within(limit, run) : run()
  }
  async onAfterRunTask(test) {
    const file = test.file.filepath
    // Written down here because Vitest may cancel everything before it has passed this on
    if (core.single && test.result?.state === 'fail') core.noteFailure(nameOf(test), file)
    const { first, rounds, test: repeated } = this.repeats ?? {}
    if (repeated === test) {
      this.repeats = undefined
      delete test.repeats
      if (first && test.result.state !== 'skip') Object.assign(test.result, first)
      rounds.report(nameOf(test), file)
    }
    await super.onAfterRunTask?.(test)
  }
  async onAfterRunFiles(files) {
    core.reportLoose((files ?? []).map((f) => f.filepath))
    await super.onAfterRunFiles?.(files)
  }
}
