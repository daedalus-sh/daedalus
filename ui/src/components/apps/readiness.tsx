import { RefreshCwIcon } from 'lucide-react'
import { cn } from '../../lib/cn'
import type { Check } from '../../lib/readiness'
import { Button } from '../ui/button'
import { Dot, Section } from '../viz'

const DOT = { ok: 'ok', warn: 'warn', unknown: 'off' } as const

/** What was found in the repository. */
export function CanItBeBuilt({
  checks,
  name,
  wrong,
  host,
  asking,
  onAgain,
}: {
  /** Null before the first answer. */
  checks: readonly Check[] | null
  name: string
  /** Why the name cannot be used. */
  wrong: string | null
  host: string
  asking: boolean
  onAgain: () => void
}) {
  return (
    <Section
      title="Can it be built?"
      aside={
        <Button variant="ghost" size="sm" className="-mr-3" onClick={onAgain} disabled={asking}>
          <RefreshCwIcon className={cn(asking && 'motion-safe:animate-spin')} /> Look again
        </Button>
      }
    >
      <ul className="m-0 list-none p-0" aria-busy={asking}>
        <Line
          dot={wrong === null ? 'ok' : 'bad'}
          name={wrong === null ? 'The name is free' : `It cannot be called ${name}`}
          what={wrong ?? host}
        />
        {checks === null ? (
          <Line dot="run" name="Looking in the repository" what="A few seconds" />
        ) : (
          checks.map((c) => <Line key={c.id} dot={DOT[c.state]} name={c.label} what={c.detail} />)
        )}
      </ul>
    </Section>
  )
}

function Line({
  dot,
  name,
  what,
}: {
  dot: 'ok' | 'warn' | 'off' | 'bad' | 'run'
  name: string
  what: string
}) {
  return (
    <li className="flex items-center gap-3.5 border-border border-b py-2.5 last:border-b-0">
      <Dot state={dot} />
      <span className="min-w-0">
        <b className="block font-semibold">{name}</b>
        <span className="block text-muted-foreground text-ui [overflow-wrap:anywhere]">{what}</span>
      </span>
    </li>
  )
}
