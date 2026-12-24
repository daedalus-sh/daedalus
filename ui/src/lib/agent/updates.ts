// Daedalus's own releases on the computers. Each updates by itself, unless "Update automatically" is
// off there; the server can only ask one to move to a version now (its policy's `agentPin`).

import type { StatusDocument } from '../../host/controller/generated'
import { AGENT_VERSION, RELEASE } from '../../host/controller/generated/constants'
import type { Machine } from '../dashboard/machines'
import { release } from '../format'
import type { NodeRow } from '../repo/nodes'
import { AGENT_PIN_FLOOR, compareVersions, releaseVersion } from './release-version.ts'

/** A version as three numbers, with any `+build` dropped; null if it is none. */
export function versionOf(v: string | null | undefined): [number, number, number] | null {
  if (v === null || v === undefined) return null
  return releaseVersion(v.split('+')[0] ?? '')
}

type Says = { releases?: Record<string, string> } | null

/**
 * What people call a build: "0.47.0" is "0.6", as this server or one of these computers says. Updates
 * go by the build, and one nobody has a name for is shown by it.
 */
export function called(build: string, ...from: Says[]): string {
  const bare = build.split('+')[0] ?? build
  if (bare === AGENT_VERSION) return RELEASE
  for (const s of from) {
    const name = s?.releases?.[bare]
    if (name !== undefined) return name
  }
  return release(build)
}

/** Whether `a` is a release newer than `b`. */
export function newer(a: string | null | undefined, b: string | null | undefined): boolean {
  const x = versionOf(a)
  const y = versionOf(b)
  return x !== null && y !== null && compareVersions(x, y) > 0
}

/** Whether the server can ask it: one from before that updates by itself and hears nothing. */
export function hearsAsk(running: string): boolean {
  const run = versionOf(running)
  return run !== null && compareVersions(run, AGENT_PIN_FLOOR) >= 0
}

/** The first version that decides for itself; one before it that hears the server waits for its word. */
const DECIDES_ITSELF: [number, number, number] = [0, 45, 0]

/** Whether a new version stays put on it until somebody presses. */
export function waitsForPress(s: StatusDocument): boolean {
  const run = versionOf(s.version)
  if (run !== null && hearsAsk(s.version) && compareVersions(run, DECIDES_ITSELF) < 0) return true
  return s.manual_updates
}

/** The release that waits on a computer to be asked for; null when there is none to press. */
export function waiting(s: StatusDocument | null, asked: string | null): string | null {
  if (s === null || s.restart_pending) return null
  const ready = s.update_ready
  return newer(ready, s.version) && ready !== asked && hearsAsk(s.version) ? ready : null
}

type Target = { id: string; name: string; running: string }

/**
 * The release "Update all" asks for: the newest any computer has ready, and the ones it reaches,
 * which run an older one, hear the server and were not asked yet.
 */
export function updateAllOf(
  machines: readonly { node: NodeRow | null; status: Machine['status'] }[],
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
    if (!hearsAsk(running) || !newer(version, running) || n.policy.agentPin === version) continue
    targets.push({ id: n.id, name: n.name, running })
  }
  return targets.length === 0 ? null : { version, targets }
}
