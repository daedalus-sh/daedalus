import { describe, expect, it } from 'vitest'
import type { Need, Provider } from '../../server/infrastructure'
import { providerOf, switchPreview } from './infrastructure'

const need = (module: string, missing: string, enabled = true): Need => ({
  module,
  need: 'login',
  enabled,
  missing,
  reason: `${module} without it`,
  via: 'sign-in',
})

const pocket: Provider = {
  name: 'Pocket ID',
  enabled: true,
  provides: ['sign-in'],
  required: true,
  dependents: [need('grocy', 'block'), need('immich', 'degrade'), need('metube', 'block', false)],
  impact: { runs: ['pocket-id'], units: ['pocket-id-clients'] },
}

describe('a role switch’s preview', () => {
  it('refuses off while a dependent that is on blocks without it, and names it', () => {
    const p = switchPreview(pocket, false)
    expect(p.refused).toBe(true)
    expect(p.blocking.map((d) => d.module)).toEqual(['grocy'])
    expect(p.degrading.map((d) => d.module)).toEqual(['immich'])
    expect(p.runs).toEqual(['pocket-id'])
    expect(p.units).toEqual(['pocket-id-clients'])
  })

  it('lets an optional role go off, saying what degrades and what stops', () => {
    const optional = { ...pocket, required: false, dependents: [need('immich', 'degrade')] }
    const p = switchPreview(optional, false)
    expect(p.refused).toBe(false)
    expect(p.degrading.map((d) => d.module)).toEqual(['immich'])
  })

  it('never refuses switching a provider on', () => {
    const p = switchPreview({ ...pocket, enabled: false }, true)
    expect(p.refused).toBe(false)
    expect(p.blocking).toEqual([])
    expect(p.runs).toEqual(['pocket-id'])
  })

  it('finds the provider, or a candidate that is off, or none', () => {
    const modules = { 'pocket-id': pocket }
    expect(providerOf({ provider: 'pocket-id', candidates: ['pocket-id'] }, modules)?.id).toBe(
      'pocket-id',
    )
    expect(providerOf({ provider: null, candidates: ['pocket-id'] }, modules)?.id).toBe('pocket-id')
    expect(providerOf({ provider: null, candidates: [] }, modules)).toBeNull()
  })
})
