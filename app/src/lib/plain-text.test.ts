import { describe, expect, it } from 'vitest'
import { stripTags } from './plain-text'

describe('stripTags', () => {
  it('removes tags and keeps the text', () => {
    expect(stripTags('<p>Fix <code>VACUUM</code> on <a href="x">tables</a></p>')).toBe(
      'Fix VACUUM on tables',
    )
  })

  it('leaves no tag behind when tags nest inside tags', () => {
    expect(stripTags('<<b>i>x</i>')).not.toMatch(/<[^>]+>/)
  })
})
