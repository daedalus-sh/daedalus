import { expect, it } from 'vitest'
import type { Part, Thing } from '../host/controller/generated'
import { countWords, emptyWords, reachWords, sorted, underWords, whoseWords } from './setup'

const thing = (over: Partial<Thing>): Thing => ({
  what: 'Port 22',
  notes: ['TCP'],
  reach: 'anyone',
  whose: { by: 'other', name: 'sshd' },
  wrong: null,
  ...over,
})
const part = (over: Partial<Part>): Part => ({
  id: 'ports',
  name: 'Open ports',
  things: [],
  more: 0,
  untold: [],
  ...over,
})
const many = (n: number, over: Partial<Thing>) => Array.from({ length: n }, () => thing(over))

it('says whether Daedalus made it, and who did if not', () => {
  expect(whoseWords({ by: 'daedalus', name: 'Photos' })).toBe('Made by Daedalus, for Photos')
  expect(whoseWords({ by: 'other', name: 'sshd' })).toBe('sshd, not made by Daedalus')
  expect(whoseWords({ by: 'unknown', name: null })).toBe('Not known who made it')
  const bare = thing({
    what: 'backup',
    whose: { by: 'other', name: 'backup' },
    notes: ['root may'],
  })
  expect(underWords(bare)).toBe('Not made by Daedalus. Root may')
  expect(underWords(thing({}))).toBe('sshd, not made by Daedalus. TCP')
  expect(reachWords('unknown')).toBe('Not known who can reach it')
  expect(reachWords(null)).toBeUndefined()
})

it('counts what is Daedalus’s, and never of a list that was cut', () => {
  const mine = thing({ whose: { by: 'daedalus', name: null } })
  expect(countWords(part({ things: [mine, thing({})] }))).toBe('1 of 2 made by Daedalus')
  expect(countWords(part({ things: [thing({})], more: 4000 }))).toBe('4001 in all')
  expect(countWords(part({ things: [mine] }))).toBeUndefined()
})

it('says empty only of what was read', () => {
  expect(emptyWords(part({}))).toBe('No port is open.')
  expect(emptyWords(part({ untold: ['The open ports could not be read.'] }))).toBeNull()
  expect(emptyWords(part({ id: 'printers' }))).toBe('Nothing.')
})

it('folds what nobody else reaches, and never what is broken', () => {
  const ports = sorted(part({ things: [thing({}), ...many(9, { reach: 'here' })] }))
  expect([ports.first.length, ports.rest.length]).toEqual([1, 9])
  const own = { whose: { by: 'system', name: 'cron' }, reach: null } as const
  const starts = sorted(
    part({ id: 'starts', things: [thing({ ...own, wrong: 'It failed' }), ...many(5, own)] }),
  )
  expect([starts.first.length, starts.rest.length]).toEqual([1, 5])
  // A few are simply shown.
  expect(sorted(part({ things: many(3, { reach: 'here' }) })).rest).toEqual([])
})
