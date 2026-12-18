import { describe, expect, it } from 'vitest'
import { openControllerRequest, runOnControllerSocket } from '../core/bridge'
import { handedStep, inspection } from './machine-steps'

const ID = '0123456789abcdef'

describe('handedStep', () => {
  it('reads each step the controller sends', () => {
    expect(handedStep({ step: 'drop-token', id: ID })).toEqual({ step: 'drop-token', id: ID })
    expect(handedStep({ step: 'release-tunnel', id: ID })).toEqual({
      step: 'release-tunnel',
      id: ID,
    })
    for (const step of [
      'after-decision',
      'sync-now',
      'request-gateway-sync',
      'refresh-runner-pins',
      'gateway-sync',
    ]) {
      expect(handedStep({ step })).toEqual({ step })
    }
    expect(handedStep({ step: 'restart-session-host', actor: 'a@b' })).toEqual({
      step: 'restart-session-host',
      actor: 'a@b',
    })
    expect(handedStep({ step: 'write-setting', key: 'providers.box', value: { x: 1 } })).toEqual({
      step: 'write-setting',
      key: 'providers.box',
      value: { x: 1 },
    })
    expect(handedStep({ step: 'teach-aoe-name', kind: 'tech', id: 906, name: 'X' })).toEqual({
      step: 'teach-aoe-name',
      kind: 'tech',
      id: 906,
      name: 'X',
    })
  })

  it('refuses anything else', () => {
    for (const bad of [
      null,
      'drop-token',
      { step: 'drop-token' },
      { step: 'drop-token', id: 'ABCDEF0123456789' },
      { step: 'release-tunnel', id: `${ID}0` },
      { step: 'restart-session-host' },
      { step: 'restart-session-host', actor: '' },
      { step: 'write-setting', key: 'anything.else', value: 1 },
      { step: 'write-setting', key: 'providers.box' },
      { step: 'teach-aoe-name', kind: 'tech', id: -1, name: 'X' },
      { step: 'teach-aoe-name', kind: 'tech', id: 1.5, name: 'X' },
      { step: 'write-node', id: ID },
    ]) {
      expect(handedStep(bad)).toBeNull()
    }
  })
})

describe('the step door', () => {
  it('is open to a POST on the controller socket alone', () => {
    const path = '/api/controller/machine-step'
    expect(runOnControllerSocket(() => openControllerRequest(path, 'POST'))).toBe(true)
    expect(runOnControllerSocket(() => openControllerRequest(path, 'GET'))).toBe(false)
    expect(openControllerRequest(path, 'POST')).toBe(false)
  })
})

describe('inspection', () => {
  it('reads a step and when it was sent', () => {
    expect(
      inspection({ inspect: { step: 'drop-token', id: ID }, since: 1_700_000_000_000 }),
    ).toEqual({ step: { step: 'drop-token', id: ID }, since: 1_700_000_000_000 })
    expect(inspection({ inspect: { step: 'gateway-sync' }, since: 5 })).toEqual({
      step: { step: 'gateway-sync' },
      since: 5,
    })
  })
  it('refuses a bad step, a missing time, and a plain step', () => {
    expect(inspection({ inspect: { step: 'drop-token', id: 'x' }, since: 5 })).toBeNull()
    expect(inspection({ inspect: { step: 'gateway-sync' } })).toBeNull()
    expect(inspection({ inspect: { step: 'gateway-sync' }, since: Number.NaN })).toBeNull()
    expect(inspection({ step: 'gateway-sync' })).toBeNull()
  })
})
