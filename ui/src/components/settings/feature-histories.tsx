import { useState } from 'react'
import type { Placement } from '../../lib/operation-types'
import { forgetIntegrationFn } from '../../server/modules'
import { CELL_QUIET } from '../table'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { NOTE, Section } from './shared'

// What the box holds of each integration. Turning one off keeps it, so this
// lists those that are off too; only this deletes it.

type Kept = Placement['kept'][number]

function HistoryRow({ kept }: { kept: Kept }) {
  const [asking, setAsking] = useState(false)
  const { run, busy, error } = useAction()
  const forget = () => {
    run(() => forgetIntegrationFn({ data: { id: kept.id } }), { onDone: () => setAsking(false) })
  }
  return (
    <li className="flex flex-wrap items-center gap-3 border-hairline border-b px-5 py-4 last:border-b-0">
      <span className="text-foreground">{kept.name}</span>
      <span className={CELL_QUIET}>{kept.rows.toLocaleString('en')} rows</span>
      <span className="ml-auto flex items-center gap-1">
        {asking ? (
          <>
            <span className="text-ui text-danger-ink">All of it, for good?</span>
            <Button size="sm" variant="destructive" disabled={busy} onClick={forget}>
              Delete
            </Button>
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => setAsking(false)}>
              Keep
            </Button>
          </>
        ) : (
          <Button
            size="sm"
            variant="outline"
            disabled={kept.rows === 0}
            onClick={() => setAsking(true)}
          >
            Delete history…
          </Button>
        )}
      </span>
      {error !== null && <span className="w-full text-danger-ink">{error}</span>}
    </li>
  )
}

export function Histories({ kept }: { kept: Kept[] }) {
  if (kept.length === 0) return null
  return (
    <Section
      title="Kept history"
      description="What each integration left on this box."
      body={
        <ul className="m-0 list-none p-0">
          {kept.map((k) => (
            <HistoryRow key={k.id} kept={k} />
          ))}
        </ul>
      }
    >
      <p className={NOTE}>
        Turning an integration off keeps its history. While one is on, a machine that reconnects
        sends its newest recordings again.
      </p>
    </Section>
  )
}
