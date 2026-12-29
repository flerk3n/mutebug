import { send } from './net'
export const TABLE = { max: 3 * 2 }

export async function save(n: number) {
  if (n > 3) {
    await send(n)
    return 'sent'
  }
  return 'kept'
}
export function render(el: HTMLElement, items: string[]) {
  el.innerHTML = items.length > 0 ? items.map((i) => `<li>${i}</li>`).join('') : 'empty'
}
export function later(fn: () => void, ms: number) {
  if (ms >= 100) setTimeout(fn, ms)
  else fn()
}
let calls = 0
export function counter() {
  calls++
  return calls > 0
}
export function limit(n: number) {
  return n < TABLE.max
}
