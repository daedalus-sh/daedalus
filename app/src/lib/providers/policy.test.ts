import { describe, expect, it } from 'vitest'
import { modelPolicies } from './policy'

describe('the policies map from a page', () => {
  it('keeps what is valid and drops the empty', () => {
    expect(
      modelPolicies({
        a: { alias: ' Gemma ', offer: false, mode: 'chat' },
        b: {},
        c: { alias: '' },
      }),
    ).toEqual({ a: { alias: 'gemma', offer: false, mode: 'chat' } })
  })
  it('refuses what the gateway would not take', () => {
    expect(() => modelPolicies({ a: { alias: 'Bad Alias' } })).toThrow(/alias/)
    expect(() => modelPolicies({ a: { mode: 'video' } })).toThrow(/mode/)
    expect(() => modelPolicies({ a: { offer: 'yes' } })).toThrow(/offer/)
    expect(() => modelPolicies([])).toThrow(/object/)
  })
})
