import { describe, expect, it } from 'vitest'
import { APPLE, appleModel } from './apple'
import { CATALOG } from './catalog'
import type { KeptParts } from './kept'
import { namedBy, partsOver } from './parts'

const at = (route: string) => `/api/${route}`
const none = partsOver(null, at)
const kept = (k: Partial<KeptParts>) => partsOver({ parts: [], pictures: {}, server: {}, ...k }, at)
const disk = {
  id: 'own-1',
  kind: 'disk' as const,
  name: 'The archive',
  detail: '',
  specs: [{ k: 'Size', v: '8 TB' }],
  match: ['ACME-8000'],
}

describe('the catalog', () => {
  it('has one part to an id, each of a shape the server keeps', () => {
    const ids = [...CATALOG, ...APPLE].map((p) => p.id)
    expect(new Set(ids).size).toBe(ids.length)
    for (const id of ids) expect(id).toMatch(/^[a-z0-9][a-z0-9-]{0,63}$/)
    expect(ids.filter((id) => id.startsWith('own-'))).toEqual([])
  })
})

describe('what a machine reports', () => {
  it('is recognised inside a longer name, in any case', () => {
    expect(none.matching('disk', 'st16000ne000-2RW103')?.name).toBe('Seagate IronWolf Pro, 16 TB')
    expect(none.matching('cpu', '12th Gen Intel(R) Core(TM) i5-12600K')?.id).toBe('intel-i5-12600k')
  })
  it('is nothing when no part knows it', () => {
    for (const said of [null, undefined, '', '  ', 'ACME-8000'])
      expect(none.matching('disk', said)).toBeNull()
    // Another kind's name is not this one's.
    expect(none.matching('board', 'i5-12600K')).toBeNull()
  })
})

describe('a finished machine', () => {
  it('is recognised by its whole identifier alone', () => {
    expect(none.matching('machine', 'Mac15,7')?.name).toBe('MacBook Pro (16-inch, Nov 2023)')
    expect(none.matching('machine', 'Mac15,14')?.name).toBe('Mac Studio (2025)')
    expect(none.matching('machine', 'Mac15,1')).toBeNull()
    expect(none.matching('machine', 'iPhone17,1')?.name).toBe('iPhone 16 Pro')
  })
  it('is the colour chosen for it, and the first until one is', () => {
    expect(none.matching('machine', 'Mac17,6')?.finish?.id).toBe('space-black')
    expect(none.matching('machine', 'Mac17,6', 'silver')?.photo?.src).toBe('/device-macbook.svg')
    expect(none.matching('machine', 'Mac17,6', 'gold')?.finish?.id).toBe('space-black')
    expect(none.colours('Mac17,6').map((p) => p.finish?.name)).toEqual(['Space Black', 'Silver'])
    expect(none.colours('Mac14,2')).toEqual([])
  })
  it('keeps its identifier when Apple made it after us', () => {
    expect(appleModel('iPhone99,1')).toBe('iPhone99,1')
  })
})

describe('what the person said', () => {
  it('names a part nobody knew, with its picture', () => {
    const p = kept({ parts: [disk], pictures: { 'own-1': { v: 'ab', width: 4, height: 3 } } })
    const found = p.matching('disk', 'ACME-8000-X')
    expect(found?.name).toBe('The archive')
    expect(found?.photo).toEqual({ src: '/api/part-picture/own-1?v=ab', width: 4, height: 3 })
    expect(p.own('own-1')).toEqual({ said: true, picture: true })
    expect(p.ofKind('disk')[0]?.id).toBe('own-1')
  })
  it('wins over the app, by a part of their own or by the id of ours', () => {
    const own = kept({ parts: [{ ...disk, match: ['ST16000NE000'] }] })
    expect(own.matching('disk', 'ST16000NE000-2RW103')?.name).toBe('The archive')

    const ours = CATALOG.find((p) => p.id === 'jonsbo-n4')
    const over = kept({ parts: [{ ...disk, id: 'jonsbo-n4', kind: 'case', name: 'The box' }] })
    expect(over.byId('jonsbo-n4')).toMatchObject({ name: 'The box', photo: ours?.photo })
    expect(over.ofKind('case')).toHaveLength(none.ofKind('case').length)
  })
  it('puts their picture on a part of ours and leaves its words', () => {
    const p = kept({ pictures: { 'mac17-6-silver': { v: '1', width: 9, height: 9 } } })
    expect(p.matching('machine', 'Mac17,6', 'silver')?.photo?.width).toBe(9)
    expect(p.matching('machine', 'Mac17,6')?.photo?.width).toBe(910)
    expect(p.own('mac17-6-silver')).toEqual({ said: false, picture: true })
  })
  it('of two of their own takes the one that knows more of the name', () => {
    const more = { ...disk, id: 'own-2', name: 'The newer one', match: ['ACME-8000-X2'] }
    const p = kept({ parts: [disk, more] })
    expect(p.matching('disk', 'ACME-8000-X2 8TB')?.id).toBe('own-2')
    expect(p.matching('disk', 'ACME-8000-X1')?.id).toBe('own-1')
  })
  it('says what the server is built of, and nothing until then', () => {
    expect(none.server('case')).toBeNull()
    expect(kept({ server: { case: 'nzxt-s340' } }).server('case')?.name).toBe('NZXT S340')
    expect(kept({ server: { case: 'own-gone' } }).server('case')).toBeNull()
  })
})

it('keeps of a name only what tells it apart', () => {
  expect(namedBy('  ACME-8000 ')).toEqual(['ACME-8000'])
  for (const said of [null, undefined, '', 'x1']) expect(namedBy(said)).toEqual([])
  expect(namedBy('a'.repeat(200))[0]).toHaveLength(120)
})
