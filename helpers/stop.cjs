// Ends this process and all it started, for when MuteBug itself is gone and can't do it
const { spawnSync } = require('node:child_process')

module.exports = () => {
  try {
    if (process.platform === 'win32')
      spawnSync('taskkill', ['/T', '/F', '/PID', String(process.pid)], { windowsHide: true })
    // MuteBug started this as the first of a group, which has the same number
    else process.kill(-process.pid, 'SIGKILL')
  } catch {
    // Not the first of a group, so there is nothing more to stop
  }
  process.exit(1)
}
