import { afterEach, describe, expect, it, vi } from 'vitest'
import { phones, qrPath, readPhones } from './phones'

afterEach(() => {
  vi.unstubAllGlobals()
})

const phone = {
  id: 'ab',
  node: '0123456789abcdef',
  username: 'ana',
  name: 'Ana’s iPhone',
  level: 'look',
  seenAt: 5,
  addedAt: 4,
  leaving: false,
}

describe('the list', () => {
  it('reads what the controller says, and drops what it cannot read', () => {
    const v = readPhones({
      tunnels: true,
      phones: [phone, { ...phone, level: 'everything', seenAt: null }, { id: 3 }],
      joining: null,
    })
    expect(v?.phones).toEqual([phone, { ...phone, level: null, seenAt: null }])
    expect(v?.tunnels).toBe(true)
    expect(readPhones({ people: [] })).toBeNull()
  })

  it('shows a waiting phone only with its key, its name and its digits', () => {
    const joining = { id: 't', username: 'ana', level: 'act', expiresAt: 9, state: 'waiting' }
    const read = (j: unknown) => readPhones({ phones: [], joining: j })?.joining
    const p = { key: 'cd', name: 'X', digits: '012 345' }
    expect(read({ ...joining, phone: p })?.phone).toEqual(p)
    expect(read({ ...joining, phone: { key: 'cd', name: 'X' } })?.phone).toBeNull()
    expect(read({ ...joining, state: 'else' })).toBeNull()
  })

  it('passes a refusal on in the controller’s words', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () =>
        Response.json({ error: 'forbidden', message: 'Only an owner.' }, { status: 403 }),
      ),
    )
    expect(await phones()).toEqual({ ok: false, error: 'forbidden', reason: 'Only an owner.' })
  })
})

describe('the picture', () => {
  it('keeps a quiet zone of four squares and says something for a full link', () => {
    const { size, d } = qrPath(`daedalus://pair?p=${'A'.repeat(260)}`)
    expect(size).toBeGreaterThan(40)
    expect(d.startsWith('M4 4h1v1h-1z')).toBe(true)
  })
})
