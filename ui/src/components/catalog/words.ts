import type { ModuleSwitch } from '../../lib/module-switch'
import { installPreview, type Shelf, setupProgress, stateOf } from '../../lib/modules/catalog'
import type { CatalogNeed } from '../../lib/operation-types'
import { SERVICES } from '../../lib/services'

/** What something needs, in words. */
export function needWords(n: CatalogNeed): string {
  const what = n.kind === 'capability' ? `A computer that offers ${n.target}` : n.target
  return n.by !== null && n.by !== n.target ? `${what}, from ${n.by}` : what
}

/** Its name, without the word every one of its kind ends in. */
export const nameOf = ({ entry }: Shelf) =>
  entry.form === 'connector' ? entry.name.replace(/ MCP$/, '') : entry.name

/** What it is, where someone wrote it down. */
export function lineOf({ id, entry }: Shelf): string {
  if (entry.form === 'connector') return 'Lets Claude use it'
  if (entry.form === 'package')
    return `${String(entry.parts.length)} ${entry.parts.length === 1 ? 'thing' : 'things'} together`
  const of = SERVICES.filter((s) => s.module === id)
  return of.length === 1 ? (of[0]?.line ?? '') : ''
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
