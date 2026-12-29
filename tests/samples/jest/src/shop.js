const LIMIT = 5 + 5

function price(count, member) {
  if (count > LIMIT && member) return count * 2
  return count * 3
}

function total(items) {
  let result = 0
  let i = 0
  while (i < items.length) {
    result += items[i]
    i++
  }
  return result
}

function unused(a, b) {
  return a + b
}

function whenOpen(hour, serve) {
  if (hour > 8) serve()
}
module.exports = { LIMIT, price, total, unused, whenOpen }
