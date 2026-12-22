import { describe, expect, it } from 'vitest'
import type { LinkStatus } from '../../host/controller/generated'
import type { ThisComputer } from '../../lib/client/computer'
import { isJoined, linkWords } from './words'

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
      title: 'Disconnected',
      sub: 'no route',
    })
  })
})
