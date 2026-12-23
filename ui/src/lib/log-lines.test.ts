import { expect, it } from 'vitest'
import { parseLog } from './log-format'
import {
  askedOf,
  barsOf,
  folded,
  likeOf,
  partOf,
  passes,
  repeats,
  sayOf,
  tally,
  told,
} from './log-lines'

let id = 0
const row = (line: string, at = '1700000000000000000') =>
  told({ id: ++id, atNs: at, line, shortened: false, ...parseLog(line) })

it('reads the message of a record, and the request of an access log', () => {
  expect(sayOf(row('{"level":"error","msg":"no answer","err":"timeout"}'))).toBe(
    'no answer: timeout',
  )
  expect(
    sayOf(
      row(
        '{"RequestMethod":"GET","RequestHost":"a.b","RequestPath":"/x","DownstreamStatus":200,"Duration":6000000}',
      ),
    ),
  ).toBe('GET a.b/x 200 in 6 ms')
  expect(sayOf(row('  plain words '))).toBe('plain words')
})
it('finds a request in plain words, and none where there is none', () => {
  expect(askedOf(row('GET /api/scans/e8b2 500 in 1155 ms'))).toEqual({
    method: 'GET',
    path: '/api/scans/e8b2',
    status: 500,
    took: '1155 ms',
  })
  expect(askedOf(row('1.2.3.4 - "POST /a HTTP/1.1" 201 12'))?.status).toBe(201)
  expect(askedOf(row('GET ready'))).toBeNull()
})
it('sees what is the same without its numbers', () => {
  expect(likeOf('page 8 of 48 read in 16 ms')).toBe(likeOf('page 9 of 48 read in 7 ms'))
  expect(partOf('job 7f3a21 finished in 12 ms')).toBe('finished in')
  const rows = [row('a 1'), row('a 1'), row('a 2'), row('b')]
  expect(folded(rows).map((f) => f.times)).toEqual([2, 1, 1])
  expect(repeats(rows).map((r) => r.times)).toEqual([3, 1])
})
it('keeps only what was picked and leaves out what was hidden', () => {
  const rows = [row('GET /a 200 in 1 ms'), row('GET /a 404 in 1 ms'), row('POST /a 500 in 1 ms')]
  expect(tally(rows, 'answer').map(([v]) => v)).toEqual(['2xx', '4xx', '5xx'])
  const only = (...p: [string, string, boolean][]) =>
    rows.filter((r) =>
      passes(
        r,
        p.map(([key, value, not]) => ({ key, value, not })),
      ),
    ).length
  expect(only(['answer', '4xx', false], ['answer', '5xx', false])).toBe(2)
  expect(only(['answer', '4xx', false], ['asked', 'POST', false])).toBe(0)
  expect(only(['asked', 'GET', true])).toBe(1)
})
it('adds the levels of a bar', () => {
  expect(
    barsOf({
      from: 0,
      to: 15,
      step: 10,
      levels: { error: [1, 0], info: [2, 3] },
      sources: [],
      hidden: 0,
    }),
  ).toEqual([
    { from: 0, to: 10, all: 3, error: 1, warn: 0 },
    { from: 10, to: 15, all: 3, error: 0, warn: 0 },
  ])
})
