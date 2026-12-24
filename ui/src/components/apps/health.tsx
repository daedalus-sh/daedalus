import { useMemo } from 'react'
import { Health, useCopies, useRuns } from '../service/health'
import { useWait } from '../together'
import type { AppRecord } from './shared'

/** How one of your apps was. */
export function AppHealth({ app }: { app: AppRecord }) {
  const runs = useRuns().value
  const copies = useCopies().value
  const mine = useMemo(
    () => runs?.runs.filter((r) => r.owner?.kind === 'app' && r.owner.id === app.name) ?? null,
    [runs, app.name],
  )
  useWait(copies === null || runs === null)
  return (
    <Health
      key={app.name}
      asked={{
        probe: app.stage === 'off' ? null : app.name,
        containers: [`app-${app.name}`],
      }}
      runs={mine}
      copies={
        copies?.services.find((c) => c.owner.kind === 'app' && c.owner.id === app.name) ?? null
      }
    />
  )
}
