import { limit } from '../src/app'
jest.retryTimes(2)
let tries = 0
test('needs a second try', () => { tries++; expect(tries).toBeGreaterThan(1); expect(limit(5)).toBe(true) })
