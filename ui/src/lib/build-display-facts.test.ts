import { describe, expect, it } from 'vitest'
import { type Detection, railpackSpoke } from './build-detect'
import { cacheHitRatio, type RunFacts } from './build-facts'
import { ACTIVE_BUILD_STATES, BUILD_STATES, isActiveBuildState } from './builds'

const RUN: RunFacts = {
  runner: 'buildkitd.service',
  cacheImported: true,
  cacheExported: false,
  stepsCached: 7,
  stepsTotal: 9,
}

describe('cacheHitRatio', () => {
  it('is the share of steps the cache answered for, and null when nobody counted', () => {
    expect(cacheHitRatio(RUN)).toBeCloseTo(7 / 9)
    expect(cacheHitRatio(null)).toBeNull()
    expect(cacheHitRatio({ ...RUN, stepsTotal: 0 })).toBeNull()
    expect(cacheHitRatio({ ...RUN, stepsCached: null })).toBeNull()
  })
})

describe('railpackSpoke', () => {
  it('keeps warn, deprecation, suggestion and error, and drops the narration', () => {
    const log = (level: string, message: string) => ({ level, message, docsPath: null })
    const detected = {
      logs: [
        log('info', 'Detected Node'),
        log('warn', 'something'),
        log('error', 'install failed'),
        log('Deprecation', 'RAILPACK_OLD is deprecated'),
      ],
    } as Detection
    expect(railpackSpoke(detected).map((l) => l.message)).toEqual([
      'something',
      'install failed',
      'RAILPACK_OLD is deprecated',
    ])
  })
})

describe('the build states', () => {
  it('calls active every state but queued and the four ends', () => {
    const rest = BUILD_STATES.filter((s) => !isActiveBuildState(s))
    expect(rest).toEqual(['queued', 'succeeded', 'failed', 'cancelled', 'superseded'])
    expect(rest.length + ACTIVE_BUILD_STATES.length).toBe(BUILD_STATES.length)
  })
})
