// The agent release the box applies to one machine (wave 6.3.8). Every agent
// fetches, verifies and keeps the newest signed release on its own; it installs
// one only when the box names it here, and never an older one than it runs.

import {
  AGENT_PIN_FLOOR,
  compareVersions,
  releaseVersion,
} from '../../../lib/agent/release-version'
import type { Machine } from '../../../lib/dashboard/machines'
import { saveNodePolicyFn } from '../../../server/nodes'
import { Button } from '../../ui/button'
import { useAction } from '../../use-action'
import { ASIDE, Band, ERROR_NOTE, HINT, Mono, NOTE_SHOWN, Stack } from '../shared'
import type { Row } from './policy'
import type { PolicyEditor } from './use-policy-editor'

/** A version as three numbers, with any `+build` dropped; null if it is none. */
export function versionOf(v: string | null | undefined): [number, number, number] | null {
  if (v === null || v === undefined) return null
  return releaseVersion(v.split('+')[0] ?? '')
}

/** Whether `a` is a release newer than `b`. */
export function newer(a: string | null | undefined, b: string | null | undefined): boolean {
  const x = versionOf(a)
  const y = versionOf(b)
  return x !== null && y !== null && compareVersions(x, y) > 0
}

/** What the row says of the release the box applies. */
export function appliedLine(pin: string | null, running: string, ready: string | null): string {
  const run = versionOf(running)
  const readyNote = ready !== null && newer(ready, running) ? `; ${ready} is kept, ready` : ''
  if (pin === null) {
    return ready !== null && newer(ready, running)
      ? `${ready} is kept, ready; the box has not applied it`
      : 'nothing applied; the agent installs no release'
  }
  const p = versionOf(pin)
  if (p !== null && run !== null && compareVersions(p, run) === 0) {
    return `held at ${pin}, the release it runs${readyNote}`
  }
  return `${pin} applied; the agent installs it when it next checks`
}

/** The release row: what runs, what is kept, what the box applies. */
export function policyAgent(ed: PolicyEditor, running: string, ready: string | null): Row[] {
  const run = versionOf(running)
  // An agent before the floor reads no apply at all; before 0.40.0 it reads
  // the key as a pin and fetches the release itself.
  const reads = run !== null && compareVersions(run, AGENT_PIN_FLOOR) >= 0
  const canApply = ready !== null && newer(ready, running) && ed.agentPin !== ready
  const canHold = ed.agentPin === null && run !== null
  return [
    {
      k: 'Agent release',
      v: (
        <Stack>
          <span className="inline-flex flex-wrap items-center gap-3 text-[0.82rem]">
            <span>
              runs <Mono>{running}</Mono>
              {ed.agentPin !== null && (
                <>
                  {' · applied '}
                  <Mono>{ed.agentPin}</Mono>
                </>
              )}
            </span>
            {canApply && (
              <Button
                size="sm"
                variant="outline"
                disabled={ed.busy || !reads}
                onClick={() => ed.applyAgent(ready)}
              >
                Apply {ready}
              </Button>
            )}
            {canHold && (
              <Button
                size="sm"
                variant="outline"
                disabled={ed.busy || !reads}
                onClick={() => ed.applyAgent(running.split('+')[0] ?? running)}
              >
                Hold at {running.split('+')[0]}
              </Button>
            )}
          </span>
          <span className={HINT}>
            {appliedLine(ed.agentPin, running, ready)}.{' '}
            {reads
              ? 'The agent installs only the release applied here, signed and newer than the one it runs; an apply never downgrades.'
              : `This agent is older than ${AGENT_PIN_FLOOR.join('.')} and installs releases by itself.`}
          </span>
        </Stack>
      ),
    },
  ]
}

/** A machine an apply-to-all reaches: approved, not a phone, its agent reads an apply. */
type Target = { id: string; name: string; running: string; pin: string | null }

/**
 * The release to offer every machine: the newest any agent keeps ready, and
 * the machines it would reach — each approved machine that runs an agent which
 * reads the box's apply, runs an older release, and has not been given it yet.
 */
export function applyAllOf(
  machines: readonly Machine[],
): { version: string; targets: Target[] } | null {
  let version: string | null = null
  for (const m of machines) {
    const r = m.status?.update_ready ?? null
    if (r !== null && versionOf(r) !== null && (version === null || newer(r, version))) version = r
  }
  if (version === null) return null
  const targets: Target[] = []
  for (const m of machines) {
    const n = m.node
    if (n === null || n.light || n.state !== 'approved') continue
    const running = m.status?.version ?? n.agentVersion
    const run = versionOf(running)
    if (run === null || compareVersions(run, AGENT_PIN_FLOOR) < 0) continue
    if (!newer(version, running) || n.policy.agentPin === version) continue
    targets.push({ id: n.id, name: n.name, running, pin: n.policy.agentPin ?? null })
  }
  return targets.length === 0 ? null : { version, targets }
}

/** "Apply <v> to every machine": one policy write per machine it reaches. */
export function ApplyEverywhere({ machines }: { machines: readonly Machine[] }) {
  const { run, busy, error, notice } = useAction()
  const offer = applyAllOf(machines)
  if (offer === null) return null
  const apply = () =>
    run(
      async () => {
        for (const t of offer.targets) {
          await saveNodePolicyFn({
            data: { id: t.id, set: { agentPin: offer.version }, unset: [] },
          })
        }
      },
      { notice: `${offer.version} applied to ${offer.targets.map((t) => t.name).join(', ')}` },
    )
  return (
    <Band>
      <span className="inline-flex flex-wrap items-center gap-3 text-[0.82rem]">
        <Button size="sm" variant="outline" disabled={busy} onClick={apply}>
          Apply {offer.version} to every machine
        </Button>
        <span className={ASIDE}>
          {offer.targets.map((t) => `${t.name} (runs ${t.running})`).join(' · ')}
        </span>
      </span>
      {error !== null && <p className={ERROR_NOTE}>{error}</p>}
      {notice !== null && <p className={NOTE_SHOWN}>{notice}</p>}
    </Band>
  )
}
