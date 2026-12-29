// Starts the project's own Jest with its own config, plus MuteBug's runner. Also the reporter
// that Jest gives the results to.
const fs = require('node:fs')
const path = require('node:path')

const job = JSON.parse(fs.readFileSync(process.env.MUTEBUG_JOB, 'utf8'))
const finish = (ran, failed, errors) => {
  const workers = Number(process.env.MUTEBUG_WORKERS) || undefined
  fs.writeFileSync(path.join(job.out, 'done.json'), JSON.stringify({ ran, failed, errors, workers }))
  process.exit(0)
}

// Every process takes memory, so there may be fewer than the project allows, but never more
const start = async (args, chain, main) => {
  try {
    const cli = require.resolve(chain[0], { paths: [path.dirname(main)] })
    const config = require(require.resolve(chain[1], { paths: [path.dirname(cli)] }))
    const { globalConfig } = await config.readConfig({ _: [], $0: '' }, process.cwd())
    process.env.MUTEBUG_WORKERS = globalConfig.maxWorkers
  } catch {
    // Then only MuteBug's own limit counts
  }
  const most = Math.min(Number(process.env.MUTEBUG_WORKERS) || Infinity, job.workers)
  return require(main).run([...args, `--maxWorkers=${most}`])
}

module.exports = class Reporter {
  onRunComplete(_, results) {
    const errors = results.testResults
      .filter((f) => f.testExecError)
      .map((f) => {
        const text = f.failureMessage ?? f.testExecError.message ?? 'could not be loaded'
        // eslint-disable-next-line no-control-regex
        const plain = text.replace(/\u001b\[\d+m/g, '').split('\n').map((l) => l.trim())
        const why = plain.find((l) => /error|cannot/i.test(l)) ?? plain.find(Boolean)
        return `${path.relative(job.dir, f.testFilePath)}: ${why}`
      })
    finish(results.numPassedTests + results.numFailedTests, results.numFailedTests, errors)
  }
}

if (require.main === module) {
  // MuteBug holds the other end open, so this ends when MuteBug itself was stopped
  const stopAll = require('./stop.cjs')
  process.stdin.on('end', stopAll).on('error', stopAll).resume()
  const from = { paths: [process.cwd()] }
  const main = require.resolve('jest', from)
  // Packages may be stored so that each one only sees its own, so this follows the chain
  const chain = ['jest-cli', 'jest-config', 'jest-circus/runner']
  process.env.MUTEBUG_USUAL_RUNNER = chain.reduce((at, next) => {
    try {
      return require.resolve(next, { paths: [path.dirname(at)] })
    } catch {
      return at
    }
  }, main)
  const which = job.tests.length
    ? ['--runTestsByPath', ...job.tests]
    : job.related
      ? ['--findRelatedTests', ...Object.keys(job.files)]
      : []
  const args = ['--ci', '--silent', '--passWithNoTests', '--coverage=false', '--watchAll=false', '--watchman=false']
  args.push(`--testRunner=${path.join(__dirname, 'jest-runner.cjs')}`)
  args.push(`--reporters=${__filename}`)
  if (job.active) args.push('--bail=1')
  start([...args, ...which], chain, main).catch((e) => finish(0, 0, [String(e?.message ?? e)]))
}
