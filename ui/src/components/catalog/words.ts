import type { ModuleSwitch } from '../../lib/module-switch'
import { installPreview, type Shelf, setupProgress, stateOf } from '../../lib/modules/catalog'
import type { CatalogNeed } from '../../lib/operation-types'
import { SERVICES } from '../../lib/services'

/** What something needs, in words. */
export function needWords(n: CatalogNeed): string {
  const what = n.kind === 'capability' ? `A computer that offers ${n.target}` : n.target
  return n.by !== null && n.by !== n.target ? `${what}, from ${n.by}` : what
}

/** What it is, for what has no page of its own among the services. */
const LINES: Record<string, string> = {
  tv: 'Jellyfin and what fills it',
  myspeed: 'Measures your internet',
  memos: 'Short notes',
  meeting: 'Where two of your computers find each other by a code',
  shotter: 'Takes pictures of pages',
  yazio: 'What you ate',
  hevy: 'Your workouts',
  grafana: 'Charts and logs',
  'app-db': 'What your apps keep',
}

const bare = (id: string) => id.replace(/-(mcp|ro)\b/g, '')

/** The service it is, or the one it lets Claude use. */
function serviceOf({ id, entry }: Shelf) {
  const base = entry.form === 'connector' ? bare(id) : id
  const of = SERVICES.filter((s) => s.module === base || s.id === base)
  return of.length === 1 ? of[0] : undefined
}

/** Its name, the one it has everywhere else. */
export const nameOf = (s: Shelf): string => serviceOf(s)?.name ?? s.entry.name.replace(/ MCP$/, '')

/** What it is, where someone wrote it down. */
export function lineOf(s: Shelf): string {
  const { id, entry } = s
  if (entry.form === 'package')
    return `${String(entry.parts.length)} ${entry.parts.length === 1 ? 'thing' : 'things'} together`
  return serviceOf(s)?.line ?? LINES[bare(id)] ?? ''
}

/** What its tile says in place of its line, when there is something to know first. */
export function tileSays(
  s: Shelf,
  switches: ModuleSwitch[],
): { dot: 'warn' | 'run' | null; says: string } | null {
  const { running, desired } = stateOf(s.id, s.entry, switches)
  if (running !== desired)
    return { dot: 'run', says: desired ? 'Added when you apply' : 'Removed when you apply' }
  const { next, total, done } = setupProgress(s.entry.setup)
  if (running) return next?.state === 'missing' ? { dot: 'warn', says: 'Not finished' } : null
  const { unmet } = installPreview(s.entry, switches)
  if (unmet[0] !== undefined) return { dot: null, says: `Needs ${needWords(unmet[0])}` }
  if (total > done)
    return {
      dot: null,
      says: `Needs ${String(total - done)} ${total - done === 1 ? 'thing' : 'things'} from you`,
    }
  return null
}
