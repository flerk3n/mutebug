/** @jest-environment jsdom */
import { counter, later, limit, render, save } from '../src/app'
import { send } from '../src/net'
jest.mock('../src/net', () => ({ send: jest.fn(async () => {}) }))
afterEach(() => { jest.clearAllMocks(); jest.useRealTimers() })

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
  expect(el.children.length).toMatchSnapshot()
})
describe('time', () => {
  let fn: jest.Mock
  beforeEach(() => { fn = jest.fn(); jest.useFakeTimers() })
  test('later', () => {
    later(fn, 500)
    expect(fn).not.toHaveBeenCalled()
    jest.advanceTimersByTime(500)
    expect(fn).toHaveBeenCalledTimes(1)
    expect.assertions(2)
  })
})
test.concurrent('counter', async () => { expect(counter()).toBe(true) })
test.each([{ n: 6 }, { n: 7 }])('limit $n', (row) => { expect(limit(row.n)).toBe(false); row.n = 0 })
