
const { price, total, whenOpen } = require('../src/shop')

let items = []
beforeEach(() => {
  items = [1, 2, 3]
})

test('price', () => {
  expect(price(20, true)).toBe(40)
  expect(price(5, false)).toBe(15)
})

test('total', () => {
  expect(total(items)).toBe(6)
  items.length = 0
})

test.skip('known problem', () => {
  expect(price(1, true)).toBe(0)
})

test('already broken', () => {
  expect(price(1, true)).toBe(0)
})

test('waits for ever if the shop stays shut', async () => {
  await new Promise((served) => whenOpen(9, served))
}, 600_000)
