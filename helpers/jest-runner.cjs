// Runs inside Jest in place of its usual test runner, and passes everything on to it. Repeats
// each test once per break it touches, by using Jest's own way of retrying failed tests.
const fs = require('node:fs')
const path = require('node:path')
const core = require('./core.cjs')

const RETRIES = Symbol.for('RETRY_TIMES')
const AT_ONCE = Symbol.for('RETRY_IMMEDIATELY')
const MANY = 1e9
const found = require(process.env.MUTEBUG_USUAL_RUNNER)
const usual = found.default ?? found

const nameOf = (test, file) => {
  const parts = [test.name]
  for (let d = test.parent; d?.parent; d = d.parent) parts.unshift(d.name)
  return `${path.relative(core.job.dir, file)} > ${parts.join(' > ')}`
}

const serve = (runtime) => {
  const cache = runtime._cacheFS ?? runtime.fileCache?.strings
  if (!cache) throw new Error('MuteBug does not support this version of Jest yet')
  const get = cache.get.bind(cache)
  cache.get = (file) => {
    const broken = core.job.files[file.replaceAll('\\', '/')]
    if (!broken) return get(file)
    const code = fs.readFileSync(broken, 'utf8')
    // Broken code uses a name TypeScript doesn't know, which would stop the tests
    return /\.[cm]?tsx?$/.test(file) ? `// @ts-nocheck\n${code}` : code
  }
}

module.exports = async (globalConfig, config, environment, runtime, file, ...rest) => {
  serve(runtime)
  environment.global.__mb__ = core.mb
  const usualHandler = environment.handleTestEvent?.bind(environment)
  // Tests that need more rounds. Older versions run other tests in between.
  const repeated = new Map()
  let failed = [] // tests that fail with nothing broken; their errors go back at the end

  const handle = (event, state) => {
    const { test } = event
    if (event.name === 'run_start' && !core.single) {
      // The project's own retries win; such tests aren't repeated here
      if (!state.describeRetryOptions?.size && !environment.global[RETRIES]) {
        environment.global[RETRIES] = MANY
        environment.global[AT_ONCE] = true
      }
    } else if (event.name === 'test_start') {
      if (repeated.has(test)) return
      if (core.leftOut(nameOf(test, file), file)) test.mode = 'skip'
      const simple = !test.concurrent && !test.failing
      const free = environment.global[RETRIES] === MANY
      if (!core.single && simple && free) repeated.set(test, { rounds: new core.Rounds() })
    } else if (event.name === 'test_skip' || event.name === 'test_todo') {
      repeated.get(test)?.rounds.cancel()
      repeated.delete(test)
    } else if (event.name === 'test_done') {
      if (core.single && test.errors.length) core.noteFailure(nameOf(test, file), file)
      const it = repeated.get(test)
      if (!it) return
      it.first ??= test.errors
      if (it.rounds.finish(test.errors.length > 0)) {
        // Jest goes round again for as long as there are errors
        test.errors = ['once more']
        return
      }
      test.errors = []
      if (it.first.length) failed.push([test, it.first])
      it.rounds.report(nameOf(test, file), file)
      repeated.delete(test)
    } else if (event.name === 'run_finish') {
      for (const [t, errors] of failed) t.errors = errors
      failed = []
    }
  }
  environment.handleTestEvent = async (event, state) => {
    await usualHandler?.(event, state)
    handle(event, state)
    // Last, so that nothing before the test itself counts
    if (event.name === 'test_start') {
      const limit = core.limitFor(nameOf(event.test, file))
      if (limit) event.test.timeout = limit
      const it = repeated.get(event.test)
      if (!it) return
      it.rounds.start()
      it.timeout ??= { ms: event.test.timeout }
      event.test.timeout = it.rounds.trying ? it.rounds.patience() : it.timeout.ms
    }
  }
  try {
    return await usual(globalConfig, config, environment, runtime, file, ...rest)
  } finally {
    core.reportLoose([file])
  }
}
