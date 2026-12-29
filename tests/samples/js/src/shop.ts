export const LIMIT = 5 + 5

export function price(count: number, member: boolean): number {
  if (count > LIMIT && member) return count * 2
  return count * 3
}

export function total(items: number[]) {
  let result = 0
  let i = 0
  while (i < items.length) {
    result += items[i]
    i++
  }
  return result
}

export function unused(a: number, b: number) {
  return a + b
}

export function both(a: number) {
  let calls = 0
  return calls++, a < 3 ? calls : 0
}

export function whenOpen(hour: number, serve: () => void) {
  if (hour > 8) serve()
}
