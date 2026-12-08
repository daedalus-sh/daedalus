// Network › Intercept's request table: the last requests the proxy saw, newest
// first, as the house table. Metadata only — the full request and response are
// mitmweb's, one click away.

import { useState } from 'react'
import { Ago } from '../../../components/ago'
import { Segmented } from '../../../components/controls'
import {
  CELL_MONO,
  CELL_QUIET,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW_DENSE,
  TableMore,
} from '../../../components/table'
import { TableSection } from '../../../components/table-section'
import { Chip, type Tone } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { bytes, DASH, ms } from '../../../lib/format'
import type { InterceptFlow } from '../data/intercept'
import { FOOT } from './shared'

/** When · tenant · request · status · time · size. Size and tenant step away first. */
const GRID =
  'grid items-center gap-x-5 px-5 grid-cols-[4.5rem_minmax(4rem,0.6fr)_minmax(12rem,3fr)_4.5rem_4rem_4.5rem] @max-[44rem]/table:grid-cols-[minmax(0,1fr)_auto] @max-[44rem]/table:gap-x-3 @max-[44rem]/table:[&>.when]:hidden @max-[44rem]/table:[&>.tenant]:hidden @max-[44rem]/table:[&>.dur]:hidden @max-[44rem]/table:[&>.size]:hidden'

/** Rows before the tail folds. */
const FIRST = 25

type Filter = 'all' | 'problems'

/** What a request's outcome looks like: only what departs from passthrough gets ink. */
function statusChip(f: InterceptFlow): { label: string; tone: Tone } | null {
  if (f.outcome === 'mocked') return { label: 'mock', tone: 'info' }
  if (f.outcome === 'tls-failed') return { label: 'TLS', tone: 'bad' }
  if (f.outcome === 'refused') return { label: 'refused', tone: 'warn' }
  if (f.outcome === 'error') return { label: 'error', tone: 'bad' }
  if (f.status === null) return null
  if (f.status >= 500) return { label: String(f.status), tone: 'bad' }
  if (f.status >= 400) return { label: String(f.status), tone: 'warn' }
  return null
}

const isProblem = (f: InterceptFlow) => f.outcome !== 'mocked' && statusChip(f) !== null

export function RequestTable({
  recent,
  multiTenant,
}: {
  recent: InterceptFlow[]
  multiTenant: boolean
}) {
  const [filter, setFilter] = useState<Filter>('all')
  const [open, setOpen] = useState(false)
  const problems = recent.filter(isProblem).length
  const rows = filter === 'all' ? recent : recent.filter(isProblem)
  const shown = open ? rows : rows.slice(0, FIRST)

  return (
    <TableSection
      title="Recent requests"
      aside={`the last ${String(recent.length)} the proxy holds · newest first`}
    >
      <div className="flex flex-wrap items-center gap-2">
        <Segmented
          value={filter}
          onChange={setFilter}
          label="Filter requests"
          className="h-8.5 max-[40rem]:min-h-10"
          options={[
            { value: 'all' as const, label: 'All', count: recent.length },
            { value: 'problems' as const, label: 'Problems', count: problems },
          ]}
        />
      </div>

      <ul className={TABLE} aria-label="Recent requests through the proxy">
        <li className={cn(GRID, TABLE_HEAD)}>
          <span className="when">When</span>
          <span className="tenant">Tenant</span>
          <span>Request</span>
          <span className="text-right">Status</span>
          <span className="dur text-right">Time</span>
          <span className="size text-right">Size</span>
        </li>
        {rows.length === 0 && (
          <li className={TABLE_EMPTY}>
            {recent.length === 0
              ? 'Nothing yet. Requests appear here as the tenants make them.'
              : 'No request matches that filter.'}
          </li>
        )}
        {shown.map((f, i) => (
          <Row key={`${String(f.t)}-${String(i)}`} f={f} multiTenant={multiTenant} />
        ))}
        {rows.length > FIRST && (
          <TableMore
            open={open}
            onToggle={() => setOpen((o) => !o)}
            more={`${String(rows.length - FIRST)} older`}
            less="Show fewer"
          />
        )}
      </ul>
      <p className={FOOT}>
        What the proxy holds in memory, so a restart empties it; each request is also one line in
        its log, below, which keeps the history. Method, host and path only: query values whose
        names look secret are redacted, and no header or body leaves the proxy this way. The full
        request and response, headers and bodies, are in mitmweb. A <b>mock</b> row was answered or
        changed by a rule (hover it for which). A <b>TLS</b> row is a tenant that refused the
        certificate the proxy made for that host: it does not trust the intercept CA, or it pins.
      </p>
    </TableSection>
  )
}

function Row({ f, multiTenant }: { f: InterceptFlow; multiTenant: boolean }) {
  const chip = statusChip(f)
  const target = `${f.host}${f.path}`
  return (
    <li className={cn(GRID, TABLE_ROW_DENSE)}>
      <span className={cn(CELL_QUIET, 'when')}>
        <Ago at={f.t * 1000} />
      </span>
      <span className={cn(CELL_MONO, 'tenant', !multiTenant && 'text-muted-foreground/70')}>
        {f.tenant}
      </span>
      <span className="flex min-w-0 flex-col justify-center py-0.5">
        <span
          className="flex min-w-0 items-baseline gap-2"
          title={f.error ?? (f.rule ? `${target} · answered by rules/${f.rule}.py` : target)}
        >
          <span className="shrink-0 font-mono text-[0.7rem] text-muted-foreground">{f.method}</span>
          <span className="min-w-0 truncate font-mono text-[0.76rem] text-foreground">
            {f.host}
            <span className="text-muted-foreground">{f.path}</span>
          </span>
        </span>
        {f.error !== null && (
          <span className="truncate text-[0.72rem] text-muted-foreground">{f.error}</span>
        )}
      </span>
      <span className="text-right">
        {chip === null ? (
          <span className={CELL_QUIET}>{f.status ?? DASH}</span>
        ) : (
          <Chip tone={chip.tone}>{chip.label}</Chip>
        )}
      </span>
      <span className={cn(CELL_QUIET, 'dur text-right')}>{f.ms === null ? DASH : ms(f.ms)}</span>
      <span className={cn(CELL_QUIET, 'size text-right')}>
        {f.respBytes > 0 ? bytes(f.respBytes) : DASH}
      </span>
    </li>
  )
}
