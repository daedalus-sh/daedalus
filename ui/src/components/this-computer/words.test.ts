import { describe, expect, it } from 'vitest'
import type { LinkStatus } from '../../host/controller/generated'
import type { ThisComputer } from '../../lib/client/computer'
import type { Link } from '../../lib/client/link'
import type { ThisPhone } from '../../lib/client/phone'
import { isJoined, linkWords, phoneWords, wayHome } from './words'

const link = (l: Partial<LinkStatus>) =>
  ({
    error: null,
    switchedOff: false,
    controller: false,
    dashboard: {
      status: { controller: { address: 'box:7443', error: null, connected: false, ...l } },
    },
  }) as unknown as ThisComputer

describe('what this computer says about itself', () => {
  it('a service that does not answer is not a computer that has not joined', () => {
    const c = { ...link({}), dashboard: null, error: 'no socket' }
    expect(linkWords(c)).toMatchObject({ tone: 'bad', sub: 'no socket' })
    expect(isJoined(c)).toBe(false)
  })
  it('joined, waiting, and out of reach', () => {
    expect(isJoined(link({ state: 'unpaired' }))).toBe(false)
    expect(isJoined(link({ state: 'pending' }))).toBe(true)
    expect(linkWords(link({ state: 'pending', pairing_code: '123 456' })).title).toContain(
      '123 456',
    )
    expect(linkWords(link({ state: 'approved', connected: true })).title).toBe('Connected')
    expect(linkWords(link({ state: 'approved', error: 'no route' }))).toMatchObject({
      title: 'Not connected',
      sub: 'no route',
    })
  })
})

describe('what this phone says about itself', () => {
  const p = {
    box: 'box.example',
    link: 'approved',
    handshake: 20,
    endpoint: '192.0.2.1:51820',
    address: '10.0.0.7',
    error: null,
  } as unknown as ThisPhone
  const at = (l: Partial<Link>): Link => ({
    at: 'away',
    trouble: null,
    ready: true,
    asOf: null,
    returns: 0,
    ...l,
  })
  it('the server has the last word, and every reason is its own', () => {
    expect(phoneWords(p, at({ at: 'here' })).title).toBe('Connected')
    expect(phoneWords(p, at({ at: 'opening' })).title).toBe('Connecting')
    expect(phoneWords(p, at({ trouble: 'removed' })).title).toBe('Removed')
    const why = (['offline', 'tunnel', 'server'] as const).map(
      (t) => phoneWords(p, at({ trouble: t })).sub,
    )
    expect(new Set(why).size).toBe(3)
  })
  it('the way home, a row each', () => {
    const tunnel = (q: Partial<ThisPhone>, l: Link = at({})) => wayHome({ ...p, ...q }, l)[0]?.v
    expect(tunnel({})).toBe('Up')
    expect(tunnel({ handshake: 400 })).toBe('Silent')
    expect(tunnel({ handshake: null })).toBe('Not up yet')
    expect(tunnel({}, at({ trouble: 'offline' }))).toBe('No network')
    expect(wayHome({ ...p, error: 'x' }, at({})).at(-1)).toEqual({ k: 'Last error', v: 'x' })
  })
})
