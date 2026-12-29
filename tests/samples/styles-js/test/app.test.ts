import { counter, later, limit, render, save } from '../src/app'
import { send } from '../src/net'
vi.mock('../src/net', () => ({ send: vi.fn(async () => {}) }))
afterEach(() => { vi.clearAllMocks(); vi.useRealTimers() })

test('save', async () => {
  expect(await save(5)).toBe('sent')
  expect(send).toHaveBeenCalledTimes(1)
  expect(await save(1)).toBe('kept')
  expect(send).toHaveBeenCalledTimes(1)
})
test('render', () => {
  const el = document.createElement('ul')
  render(el, ['a', 'b'])
  expect(el.innerHTML).toMatchSnapshot()
  expect(el.children.length).toMatchInlineSnapshot(`2`)
})
test('later', () => {
  vi.useFakeTimers()
  const fn = vi.fn()
  later(fn, 500)
  expect(fn).not.toHaveBeenCalled()
  vi.advanceTimersByTime(500)
  expect(fn).toHaveBeenCalledOnce()
})
test.concurrent('counter', async () => { expect(counter()).toBe(true) })
test('limit', { retry: 2 }, () => { expect(limit(5)).toBe(true) })
test.each([{ n: 6 }, { n: 7 }])('limit $n', (row) => { expect(limit(row.n)).toBe(false); row.n = 0 })
