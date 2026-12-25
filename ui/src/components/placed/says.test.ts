import { describe, expect, it } from 'vitest'
import type { PlacedApp } from '../../host/controller/generated'
import { elsewhere, moving, says } from './says'

const at = (more: Partial<PlacedApp>): PlacedApp => ({
  app: 'memos',
  name: 'Memos',
  computer: 'c1',
  computerName: 'studio',
  gone: false,
  reached: true,
  now: 'runs',
  data: true,
  deleting: false,
  sent: true,
  refused: null,
  said: null,
  entered: [],
  mark: '',
  ...more,
})

describe('how an app on another computer stands', () => {
  it('waits for a computer that is away, and says when it goes on', () => {
    expect(says(at({ now: 'waiting', reached: false }))).toEqual({
      dot: 'run',
      words: 'Waits for studio',
      sub: 'It starts when studio is back.',
    })
    expect(says(at({ now: 'leaving', deleting: true, reached: false }))).toEqual({
      dot: 'run',
      words: 'Being deleted from studio',
      sub: 'It goes when studio is back.',
    })
  })
  it('gives the reason the computer gave', () => {
    const p = at({ now: 'refused', data: false, refused: 'studio has 1 GB of free memory.' })
    expect(says(p).sub).toBe('studio has 1 GB of free memory. Nothing of it is there.')
    expect(elsewhere(p)).toBe(false)
  })
  it('says where the data is once it is off, or its computer has left', () => {
    expect(says(at({ now: 'off' })).sub).toBe('Its data is still on studio.')
    const gone = at({ now: 'waiting', gone: true })
    expect(says(gone).words).toBe('studio is no longer one of your computers')
    expect(moving(gone)).toBe(false)
  })
})
