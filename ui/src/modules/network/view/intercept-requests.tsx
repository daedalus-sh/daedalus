import { useState } from 'react'
import { Ago } from '../../../components/ago'
import { Segmented } from '../../../components/controls'
import { Find, useCut } from '../../../components/cut'
import {
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW,
} from '../../../components/table'
import { Chip, Section, type Tone } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { bytes, DASH, ms } from '../../../lib/format'
import type { InterceptFlow } from '../data/intercept'

const GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1fr)_7rem_5rem_5rem_6rem]',
  '@max-[44rem]/table:grid-cols-[minmax(0,1fr)_auto] @max-[44rem]/table:gap-x-3',
)
const WIDE = '@max-[44rem]/table:hidden'

/** How it ended, where that is not simply an answer. */
function ended(f: InterceptFlow): { label: string; tone: Tone } | null {
  if (f.outcome === 'mocked') return { label: 'Answered here', tone: 'info' }
  if (f.outcome === 'tls-failed') return { label: 'Not trusted', tone: 'bad' }
  if (f.outcome === 'refused') return { label: 'Refused', tone: 'warn' }
  if (f.outcome === 'error') return { label: 'Failed', tone: 'bad' }
  if (f.status !== null && f.status >= 400)
    return { label: String(f.status), tone: f.status >= 500 ? 'bad' : 'warn' }
  return null
}
const wrong = (f: InterceptFlow) => f.outcome !== 'mocked' && ended(f) !== null

/** The last requests. What was in them is in mitmweb and not here. */
export function Requests({ recent, many }: { recent: InterceptFlow[]; many: boolean }) {
  const [show, setShow] = useState<'all' | 'wrong'>('all')
  const [q, setQ] = useState('')
  const word = q.trim().toLowerCase()
  const rows = recent
    .filter((f) => show === 'all' || wrong(f))
    .filter((f) => `${f.tenant} ${f.method} ${f.host}${f.path}`.toLowerCase().includes(word))
  const { shown, more } = useCut(rows, 10, word !== '')
  return (
    <Section
      title="Last requests"
      aside={<Find value={q} onChange={setQ} label="Find a request" />}
    >
      <Segmented
        value={show}
        onChange={setShow}
        label="Which requests"
        className="mb-3.5 self-start"
        options={[
          { value: 'all', label: 'All', count: recent.length },
          { value: 'wrong', label: 'Went wrong', count: recent.filter(wrong).length },
        ]}
      />
      <ul className={TABLE} aria-label="Last requests">
        <li className={cn(GRID, TABLE_HEAD)}>
          <span>To</span>
          <span className={WIDE}>When</span>
          <span className={cn(WIDE, 'text-right')}>Took</span>
          <span className={cn(WIDE, 'text-right')}>Size</span>
          <span className="text-right">Answer</span>
        </li>
        {rows.length === 0 && (
          <li className={TABLE_EMPTY}>
            {recent.length === 0 ? 'Nothing since it started' : 'No request like that'}
          </li>
        )}
        {shown.map((f, i) => (
          <Line key={`${String(f.t)}-${String(i)}`} f={f} many={many} />
        ))}
      </ul>
      {more}
      <p className="explain">
        Kept until it starts again; its log has a line for each one and keeps them longer. What
        looks like a secret in an address is hidden, and what was sent is only in mitmweb. "Not
        trusted" is a service that does not accept the certificate below.
      </p>
    </Section>
  )
}

function Line({ f, many }: { f: InterceptFlow; many: boolean }) {
  const end = ended(f)
  return (
    <li className={cn(GRID, TABLE_ROW)}>
      <span
        className="flex min-w-0 flex-col"
        title={f.rule ? `Answered by the rule ${f.rule}` : `${f.scheme}://${f.host}${f.path}`}
      >
        <span className={CELL_NAME}>{f.host}</span>
        <span className={CELL_SUB}>
          {[...(many ? [f.tenant] : []), `${f.method} ${f.path}`].join(' · ')}
        </span>
        {f.error !== null && <span className={CELL_SUB}>{f.error}</span>}
      </span>
      <span className={cn(CELL_QUIET, WIDE)}>
        <Ago at={f.t * 1000} />
      </span>
      <span className={cn(CELL_QUIET, WIDE, 'text-right')}>{f.ms === null ? DASH : ms(f.ms)}</span>
      <span className={cn(CELL_QUIET, WIDE, 'text-right')}>
        {f.respBytes > 0 ? bytes(f.respBytes) : DASH}
      </span>
      <span className="text-right">
        {end === null ? (
          <span className={CELL_QUIET}>{f.status ?? DASH}</span>
        ) : (
          <Chip tone={end.tone}>{end.label}</Chip>
        )}
      </span>
    </li>
  )
}
