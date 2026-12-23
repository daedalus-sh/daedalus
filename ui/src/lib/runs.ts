import type { Run, RunState } from '../host/controller/generated'
import { called } from './called'
import { duration, since, until } from './format'

// Everything that runs, in words.

export type RunFilter = 'all' | 'apps' | 'helper' | 'always' | 'scheduled' | 'start' | 'deploy'
export const RUN_FILTERS: readonly { value: RunFilter; label: string }[] = [
  { value: 'all', label: 'All' },
  { value: 'apps', label: 'Apps' },
  { value: 'helper', label: 'Helpers' },
  { value: 'always', label: 'Always on' },
  { value: 'scheduled', label: 'Timed' },
  { value: 'start', label: 'At start' },
  { value: 'deploy', label: 'Deploys' },
]

export const STATE: Record<RunState, string> = {
  running: 'Running',
  working: 'Working',
  done: 'Done',
  idle: 'Waits',
  off: 'Off',
  restarting: 'Starts again',
  failed: 'Failed',
}

export const runName = (r: Run): string => called(r.container ?? r.id)

/** What it is for. A container says only the name of its unit, so there it is what it belongs to. */
export function runFor(r: Run): string {
  if (r.container === null && r.says !== r.id)
    return r.says.replace(/^Claude Code session .*/, 'A session of Claude Code')
  if (r.owner === null) return 'Nothing claims it'
  if (r.owner.kind === 'app') return 'An app of yours'
  return r.owner.name === runName(r) ? 'A service' : `Part of ${r.owner.name}`
}

export const isRun = (r: Run, f: RunFilter): boolean =>
  f === 'all' || (f === 'apps' ? r.owner?.kind === 'app' && r.kind === 'always' : r.kind === f)

const RANK: Record<RunState, number> = {
  failed: 0,
  restarting: 1,
  working: 2,
  running: 3,
  idle: 4,
  done: 4,
  off: 5,
}
/** What failed first, then what runs, each by name. */
export const byNeed = (a: Run, b: Run): number =>
  RANK[a.state] - RANK[b.state] || runName(a).localeCompare(runName(b))

/** How long it is up, when it runs next, or when it last did. */
export function runWhen(r: Run, now: number): string {
  if (r.state === 'running' || r.state === 'working')
    return r.startedAt === null ? '' : `Up ${duration(now / 1000 - r.startedAt)}`
  if (r.nextAt !== null) return `Next ${until(r.nextAt - now / 1000)}`
  const at = r.changedAt ?? r.startedAt
  return at === null ? '' : since(now / 1000 - at)
}

export function finds(r: Run, q: string): boolean {
  const all = `${runName(r)} ${r.id} ${r.says} ${r.owner?.name ?? ''}`.toLowerCase()
  return q
    .toLowerCase()
    .split(/\s+/)
    .every((w) => all.includes(w))
}
