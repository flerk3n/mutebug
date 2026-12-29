// The part shared by the Vitest and Jest helpers: the switch in the broken code, and the
// decision about which rounds a test needs.
const fs = require('node:fs')
const path = require('node:path')
const { threadId } = require('node:worker_threads')

const job = JSON.parse(fs.readFileSync(process.env.MUTEBUG_JOB, 'utf8'))
const me = `${process.pid}-${threadId}`
const log = path.join(job.out, `log-${me}.jsonl`)
// Kept here because some tests replace the clock
const now = performance.now.bind(performance)
const [setTimer, clearTimer] = [setTimeout, clearTimeout]
const write = (o) => fs.appendFileSync(log, JSON.stringify(o) + '\n')
// Tests slower than this (in ms) aren't repeated here. Quicker ones catch most breaks, and what
// is left gets a run of its own.
const SLOW = 500
// The same for many repeats together: past this time (in ms), what is left is shared out over
// several runs at once
const BUDGET = job.budget ?? Infinity
let spent = 0
const killedFile = (id) => path.join(job.out, 'killed', String(id))
const skip = new Set(job.skip)
const leaveOut = new Set(job.leave_out)

// Stop when the main process was stopped
const parent = process.ppid
setInterval(() => process.ppid !== parent && process.exit(1), 1000).unref()

let active = job.active ?? 0
let fired = false
// One slot per break. Plain arrays, because this runs millions of times in some tests.
const slots = () => new Uint8Array(job.count + 1)
const notes = () => ({
  hits: slots(), // breaks whose code ran
  // Those that would have given a different value at least once. The rest can't change the
  // outcome, so nothing is repeated for them.
  felt: slots(),
  // Those where that is certain, so that nothing is claimed that may not be true
  differed: slots(),
  // How often each break's code started but gave no value, as when it throws
  open: new Int32Array(job.count + 1),
})
const wipe = (n) => [n.hits, n.felt, n.differed, n.open].forEach((list) => list.fill(0))
const mattered = (n) => (id) => n.felt[id] || n.open[id] > 0
const during = notes() // while a test runs
const outside = notes() // while files load, and in setup shared by several tests
let at = outside
const listed = (list) => Array.from(list.keys()).filter((id) => list[id])

const VALUES = { true: true, false: false, undefined }
const checks = new Map(
  Object.entries(job.checks ?? {}).map(([k, list]) => [
    Number(k),
    list.map(([id, kind, other]) => [id, kind === 'is', VALUES[other], kind !== 'logic']),
  ]),
)
const checked = slots()
for (const list of checks.values()) for (const [id] of list) checked[id] = 1

// Every question the code asks counts as a step. A broken test that takes far more steps than
// usual is in an endless loop. Steps don't depend on how busy the computer is; seconds do.
let steps = 0
let maxSteps = Infinity
let deadline = active ? now() + job.limit : Infinity

const step = () => {
  if (++steps > maxSteps || ((steps & 1023) === 0 && now() > deadline)) {
    // Leaves some room, in case the code catches this and still needs to clean up
    maxSteps = steps + 1000
    deadline = now() + 1000
    throw new Error('MuteBug: took too long')
  }
}

/** `__mb__(id)` in the user's code asks: is this break on right now? */
const mb = (id) => {
  if (active === 0) {
    steps++
    at.hits[id] = 1
    if (checked[id]) at.open[id]++
    else at.felt[id] = 1
  } else step()
  if (id !== active) return false
  return (fired = true)
}
mb.loop = step

/** Passes a value on, and notes which breaks would have given another one */
mb.see = (key, value) => {
  if (active !== 0) return value
  const list = checks.get(key)
  for (let i = 0; i < list.length; i++) {
    const [id, exact, other, certain] = list[i]
    // Code that started in one place and ended in another, as leftover async work can
    if (at.open[id]-- <= 0) at.felt[id] = 1
    // `&&` and `||` agree when both sides do, which is certain in one of two cases
    if ((exact ? value : !!value) !== other) {
      at.felt[id] = 1
      if (certain) at.differed[id] = 1
    }
  }
  return value
}

const OPS = {
  '<': (a, b) => a < b,
  '<=': (a, b) => a <= b,
  '>': (a, b) => a > b,
  '>=': (a, b) => a >= b,
  '+': (a, b) => a + b,
  '-': (a, b) => a - b,
  '*': (a, b) => a * b,
  '/': (a, b) => a / b,
  '%': (a, b) => a % b,
}
const simple = (v) => v === null || (typeof v !== 'object' && typeof v !== 'function')

/** An operator that can be swapped for another. Works out both, to see if they differ. */
mb.op = (id, normal, other, a, b) => {
  if (active === 0) {
    steps++
    at.hits[id] = 1
    if (!at.differed[id]) {
      let same = false
      if (simple(a) && simple(b)) {
        try {
          same = Object.is(OPS[normal](a, b), OPS[other](a, b))
          if (!same) at.differed[id] = 1
        } catch {}
      }
      if (!same) at.felt[id] = 1
    }
  } else step()
  if (id !== active) return OPS[normal](a, b)
  fired = true
  return OPS[other](a, b)
}

const patience = (usual) => usual * 3 + 1000

/** Runs one test several times: as it is, once per break that could matter, and as it is again */
class Rounds {
  constructor() {
    this.stage = 'normal'
    this.queue = []
    this.kills = []
    // Breaks still in doubt: they never ran again, as when the code remembers earlier results,
    // or this test is too slow to repeat
    this.silent = []
    this.later = [] // breaks there was no time for
    this.hits = []
    this.felt = []
  }
  start() {
    this.ran = true
    this.began = now()
    at = during
    wipe(during)
    steps = 0
    fired = false
    if (this.stage === 'break') {
      this.current = this.queue.shift()
      fs.writeFileSync(path.join(job.out, `now-${me}`), String(this.current))
      active = this.current
      maxSteps = this.steps * 20 + 10_000
      deadline = this.began + this.patience()
    }
  }
  /** How long (in ms) a broken test may take. One that waits for something that never comes
   * would otherwise wait until its own time limit, which can be a minute. */
  patience() {
    return patience(this.time)
  }
  /** Whether a break is being tried right now */
  get trying() {
    return this.ran && this.stage === 'break'
  }
  /** The test turned out not to run at all */
  cancel() {
    this.ran = false
    at = outside
  }
  /** Takes the result of a round, and says whether another one is needed */
  finish(failed) {
    this.ran = false
    at = outside
    active = 0
    deadline = maxSteps = Infinity
    if (this.stage === 'normal') {
      this.failed = failed
      this.time = now() - this.began
      this.steps = steps
      this.hits = listed(during.hits).filter((id) => !skip.has(id))
      this.felt = this.hits.filter(mattered(during))
      this.differed = this.hits.filter((id) => during.differed[id])
      this.queue = failed ? [] : this.felt.filter((id) => !fs.existsSync(killedFile(id)))
      if (this.time > SLOW) [this.silent, this.queue] = [this.queue, []]
      if (spent > BUDGET) [this.later, this.queue] = [this.queue, []]
      this.stage = this.queue.length ? 'check' : 'done'
    } else if (this.stage === 'check') {
      // A test that fails the second time with nothing broken can't be repeated safely
      this.unsure = failed
      this.stage = failed ? 'done' : 'break'
    } else if (this.stage === 'break') {
      if (failed) this.kills.push(this.current)
      else if (!fired) this.silent.push(this.current)
      spent += now() - this.began
      if (spent > BUDGET) [this.later, this.queue] = [this.queue, []]
      if (!this.queue.length) this.stage = this.kills.length ? 'recheck' : 'done'
    } else if (this.stage === 'recheck') {
      // Something leaked from a broken round, so its results can't be trusted
      this.unsure = failed
      this.stage = 'done'
    }
    return this.stage !== 'done'
  }
  /** Writes down what was learned */
  report(test, file) {
    if (this.failed) return write({ failed: test, file })
    if (!this.hits.length) return
    for (const id of this.unsure ? [] : this.kills) fs.writeFileSync(killedFile(id), test)
    const unsure = this.unsure ? this.felt : this.silent
    const { hits, felt, differed } = this
    const later = this.unsure ? [] : this.later
    write({ test, file, hits, felt, differed, unsure, later, took: Math.ceil(this.time) })
  }
}

/** Fails if `run` takes longer than `ms` */
const within = (ms, run) =>
  new Promise((done, fail) => {
    const timer = setTimer(() => fail(new Error('MuteBug: took too long')), ms)
    Promise.resolve()
      .then(run)
      .then(done, fail)
      .finally(() => clearTimer(timer))
  })

module.exports = {
  job,
  within,
  mb,
  Rounds,
  /** Whether this run is about one break only */
  single: Boolean(job.active),
  leftOut(test, file) {
    const only = job.only?.[file]
    return Boolean((only && !only.includes(test)) || leaveOut.has(test))
  },
  /** The time limit (in ms) for a test in a run about one break, if its usual time is known.
   * More than while repeating, since several such runs go on at once. */
  limitFor(test) {
    const usual = job.active ? job.took?.[test] : undefined
    return usual === undefined ? undefined : patience(usual) * 2
  },
  noteFailure: (test, file) => write({ failed: test, file }),
  /** Breaks touched outside any test that can be repeated */
  reportLoose(files) {
    if (job.active || !outside.hits.includes(1)) return
    const all = listed(outside.hits)
    for (const file of files) write({ file, outside: all, loose: all.filter(mattered(outside)) })
    wipe(outside)
  },
}
