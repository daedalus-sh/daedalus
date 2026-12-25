import { describe, expect, it } from 'vitest'
import { readMeeting } from './meeting'

const now = {
  id: 'r1',
  stage: 'met',
  code: null,
  link: null,
  until: 9,
  why: null,
  them: { name: 'Attic', system: 'linux', phone: false, key: 'ab' },
}

describe('the code a home shows', () => {
  it('reads who came by it, and nobody without a key', () => {
    expect(readMeeting({ on: true, now })?.now).toEqual(now)
    expect(
      readMeeting({ on: true, now: { ...now, them: { name: 'Attic' } } })?.now?.them,
    ).toBeNull()
  })

  it('takes no stage it does not know, and no refusal for an answer', () => {
    expect(readMeeting({ on: true, now: { ...now, stage: 'else' } })).toEqual({
      on: true,
      now: null,
    })
    expect(readMeeting({ on: false, now: null })).toEqual({ on: false, now: null })
    expect(readMeeting({ ok: false, error: 'off', reason: 'No.' })).toBeNull()
  })
})
