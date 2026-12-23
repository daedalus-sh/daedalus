import { describe, expect, it } from 'vitest'
import { type ImageState, type RepoBuild, readiness } from './readiness'

const IMAGE = 'registry.example.org/app:latest'
const states = (imageState: ImageState, repoBuild: RepoBuild) =>
  readiness({ imageState, repoBuild, effectiveImage: IMAGE }).map((c) => c.state)

describe('readiness', () => {
  it('an app that was never built is where every new app starts', () => {
    expect(states('missing', 'railpack')).toEqual(['ok', 'ok'])
    expect(states('missing', 'dockerfile')).toEqual(['ok', 'ok'])
  })

  it('only a repository that says nothing of its build is worth a warning', () => {
    expect(states('missing', 'none')).toEqual(['warn', 'ok'])
  })

  it('what cannot be seen is unknown, not a failure', () => {
    expect(states('unverifiable', 'unknown')).toEqual(['unknown', 'unknown'])
  })

  it('names the image it is about', () => {
    const checks = readiness({ imageState: 'missing', repoBuild: 'none', effectiveImage: IMAGE })
    expect(checks[1]?.detail).toContain(IMAGE)
  })
})
