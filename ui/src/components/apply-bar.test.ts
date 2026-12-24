import { describe, expect, it, vi } from 'vitest'

vi.mock('../server/registry', () => ({}))

import { failedTitle, leftUnwell } from './apply-bar'

describe('what the bar says of the last Apply', () => {
  it('never claims a put back that did not happen', () => {
    const say = (outcome: Parameters<typeof failedTitle>[0]['outcome']) =>
      failedTitle({ outcome, phase: 'switching' })
    expect(say('unchanged')).toBe('Apply stopped at “Starting what changed”.')
    expect(say('put-back')).toBe('Apply failed at “Starting what changed” and was put back.')
    expect(say('not-put-back')).toBe(
      'Apply failed at “Starting what changed” and was not put back.',
    )
    // The reaper's: the run was killed before it could say.
    expect(say('')).toBe('Nobody saw how this Apply ended. It was last at “Starting what changed”.')
  })

  it('names something not well for an hour, and only after an Apply that worked', () => {
    const at = '2026-12-22T10:00:00+00:00'
    const now = Date.parse(at)
    const s = { state: 'done', outcome: 'unhealthy', finishedAt: at } as const
    expect(leftUnwell(s, now + 60_000)).toBe(true)
    expect(leftUnwell(s, now + 61 * 60_000)).toBe(false)
    expect(leftUnwell({ ...s, outcome: 'applied' }, now)).toBe(false)
    expect(leftUnwell({ ...s, state: 'running' }, now)).toBe(false)
  })
})
