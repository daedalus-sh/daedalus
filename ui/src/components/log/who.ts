import { FileText, House, Layers, type LucideIcon, Settings2, SquareTerminal } from 'lucide-react'
import { useCallback, useMemo } from 'react'
import type { Owner } from '../../host/controller/generated'
import { called } from '../../lib/called'
import { type LogSource, logName } from '../../lib/log-source'
import { runName } from '../../lib/runs'
import { useRuns } from '../server/reads'

/** Whose log it is, as a person calls it. */
export type LogOwner = { name: string; owner: Owner | null; icon: LucideIcon }

const iconOf = (s: LogSource): LucideIcon =>
  'home' in s
    ? House
    : 'container' in s
      ? SquareTerminal
      : 'stack' in s
        ? Layers
        : 'job' in s
          ? FileText
          : Settings2

export function useWho(): (s: LogSource) => LogOwner {
  const { value } = useRuns()
  const known = useMemo(() => {
    const by = new Map<string, LogOwner>()
    for (const r of value?.runs ?? []) {
      if (r.logs === null) continue
      const own = (r.container ?? r.id).replace(/^podman-/, '')
      const id = r.owner?.id
      // The service itself goes by its name; what runs beside it by its own.
      const itself = r.container !== null && (own === id || own === `app-${id ?? ''}`)
      const name = itself && r.owner !== null ? r.owner.name : runName(r)
      by.set(JSON.stringify(r.logs), { name, owner: r.owner, icon: iconOf(r.logs) })
      if (id !== undefined && itself)
        by.set(JSON.stringify({ stack: id }), { name, owner: r.owner, icon: Layers })
    }
    return by
  }, [value])
  return useCallback(
    (s) =>
      known.get(JSON.stringify(s)) ?? {
        name: 'home' in s ? logName(s) : called(logName(s)),
        owner: null,
        icon: iconOf(s),
      },
    [known],
  )
}
