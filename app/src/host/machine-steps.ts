/**
 * The steps of a machine decision the controller hands back to this app once
 * it owns the machines (wave 6.3.4, agent/src/controller/decisions/exec.rs
 * `Effects`): those on tables this app keeps until their own wave (a phone's
 * API token and its tunnel until 6.4.3, the settings row, the Age of Empires
 * names), and the consequences that read the `nodes` copy, which the
 * controller has fed before it asks. Each one is what the decision itself
 * would have done here, in the decision's order; the controller never writes
 * `nodes` through this door.
 */

import type { Ctx } from '../core/ctx'
import { isRecord } from '../lib/is-record'

/** One step, as the controller sends it. */
export type HandedStep =
  | { step: 'drop-token'; id: string }
  | { step: 'release-tunnel'; id: string }
  | { step: 'after-decision' }
  | { step: 'sync-now' }
  | { step: 'request-gateway-sync' }
  | { step: 'refresh-runner-pins' }
  | { step: 'restart-session-host'; actor: string }
  | { step: 'gateway-sync' }
  | { step: 'write-setting'; key: 'providers.box'; value: unknown }
  | { step: 'teach-aoe-name'; kind: string; id: number; name: string }

const NODE_ID = /^[0-9a-f]{16}$/

/** The step a body names, or null for anything else. */
export function handedStep(v: unknown): HandedStep | null {
  if (!isRecord(v) || typeof v.step !== 'string') return null
  const id = typeof v.id === 'string' && NODE_ID.test(v.id) ? v.id : null
  switch (v.step) {
    case 'drop-token':
    case 'release-tunnel':
      return id === null ? null : { step: v.step, id }
    case 'after-decision':
    case 'sync-now':
    case 'request-gateway-sync':
    case 'refresh-runner-pins':
    case 'gateway-sync':
      return { step: v.step }
    case 'restart-session-host':
      return typeof v.actor === 'string' && v.actor !== '' ? { step: v.step, actor: v.actor } : null
    case 'write-setting':
      return v.key === 'providers.box' && 'value' in v
        ? { step: v.step, key: v.key, value: v.value }
        : null
    case 'teach-aoe-name':
      return typeof v.kind === 'string' &&
        typeof v.id === 'number' &&
        Number.isSafeInteger(v.id) &&
        v.id >= 0 &&
        typeof v.name === 'string'
        ? { step: v.step, kind: v.kind, id: v.id, name: v.name }
        : null
    default:
      return null
  }
}

/** Run one step; its answer, for the two the decision replies with. */
export async function runHandedStep(ctx: Ctx, s: HandedStep): Promise<unknown> {
  const nodes = await import('../core/nodes')
  switch (s.step) {
    case 'drop-token':
      await nodes.dropNodeToken(s.id)
      return null
    case 'release-tunnel': {
      const { releaseTunnel } = await import('./enroll')
      const { enrollStore } = await import('../lib/repo/enroll')
      await releaseTunnel({ store: enrollStore, wg: await nodes.boxWgEasy() }, s.id)
      return null
    }
    case 'after-decision':
      await nodes.afterDecision(ctx)
      return null
    case 'sync-now':
      await nodes.syncNow(ctx)
      return null
    case 'request-gateway-sync': {
      const { requestGatewaySync } = await import('./gateway-sync')
      requestGatewaySync()
      return null
    }
    case 'refresh-runner-pins': {
      // The controller's runner pass reads `failed` into its notes.
      const { refreshRunnerPins } = await import('./runners/release')
      return refreshRunnerPins(ctx)
    }
    case 'restart-session-host': {
      const { restartSessionHost } = await import('./session-host')
      return restartSessionHost(ctx, { actor: s.actor })
    }
    case 'gateway-sync': {
      const { syncGateway } = await import('./gateway-sync')
      return syncGateway(ctx)
    }
    case 'write-setting': {
      const { writeSetting } = await import('../lib/repo/settings')
      await writeSetting(s.key, s.value)
      return null
    }
    case 'teach-aoe-name': {
      const { NAME_KINDS } = await import('../lib/aoe/analysis')
      const kind = NAME_KINDS.find((k) => k === s.kind)
      if (kind === undefined) throw new Error('not a name kind')
      const { teach } = await import('../core/aoe/catalogue')
      await teach(kind, s.id, s.name)
      return null
    }
  }
}

/** A handed step that lost its answer, and when the controller sent it (ms). */
export type Inspection = { step: HandedStep; since: number }

/** The inspection a body names, or null for anything else. */
export function inspection(v: unknown): Inspection | null {
  if (!isRecord(v) || typeof v.since !== 'number' || !Number.isFinite(v.since)) return null
  const step = handedStep(v.inspect)
  return step === null ? null : { step, since: v.since }
}

/**
 * Whether a handed step that lost its answer took effect, from what this
 * app's tables say now: true, false, or null while that cannot be told yet.
 * Reads only, and never runs the step again (the controller settles the run
 * on the answer, agent/src/controller/decisions/exec.rs `reconcile`). The
 * session host's restart is the controller's own to read; the steps that
 * are only asked for never leave a run in doubt.
 */
export async function inspectHandedStep(i: Inspection): Promise<boolean | null> {
  const s = i.step
  switch (s.step) {
    case 'drop-token': {
      const { hasNodeToken } = await import('../lib/repo/node-tokens')
      return !(await hasNodeToken(s.id))
    }
    case 'release-tunnel': {
      const { enrollStore } = await import('../lib/repo/enroll')
      return (await enrollStore.tunnelOf(s.id)) === null
    }
    case 'gateway-sync': {
      // A sync converges: one begun since is what the lost one was for.
      const { lastGatewaySync } = await import('./gateway-sync')
      const last = lastGatewaySync()
      if (last === null || last.at < i.since) return null
      return last.error === null
    }
    case 'write-setting': {
      const { isDeepStrictEqual } = await import('node:util')
      const { readSetting } = await import('../lib/repo/settings')
      const held = await readSetting(s.key, (v): v is unknown => v !== undefined)
      return isDeepStrictEqual(held, s.value)
    }
    case 'teach-aoe-name': {
      const { taughtNames } = await import('../lib/repo/aoe')
      const row = (await taughtNames()).find((r) => r.kind === s.kind && r.id === s.id)
      const name = s.name.trim()
      return name === '' ? row === undefined : row?.name === name
    }
    default:
      return null
  }
}
