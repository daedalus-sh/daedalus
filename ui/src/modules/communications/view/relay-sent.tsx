import { useState } from 'react'
import { Segmented } from '../../../components/controls'
import { useCut } from '../../../components/cut'
import {
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_HEAD,
  TABLE_ROW,
} from '../../../components/table'
import { BarList, Chip, Section } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import type { RelayDelivery, RelayLog } from '../../../lib/dashboard/mail-relay'
import { bytes, DASH, num } from '../../../lib/format'
import { jobName } from '../../../lib/jobs'
import type { RelayCaller } from '../data/relay'
import { unitName } from './shared'

// The mails themselves: who sent them, and each one with what the mail server answered.

/** What a mail was about: the job that failed, or the program that wrote. */
const about = (x: { unit: string; about: string | null }): string =>
  x.about === null
    ? jobName(unitName(x.unit))
    : `${jobName(unitName(x.about).replace(/^podman-/, ''))} failed`

export function Callers({ callers, at }: { callers: RelayCaller[]; at: (ms: number) => string }) {
  const { shown, more } = useCut(callers, 6)
  return (
    <Section title="What they were about">
      <BarList
        items={shown.map((c) => ({
          label: about(c),
          value: c.sent + c.failed,
          display: [
            num(c.sent + c.failed),
            c.failed > 0 ? `${num(c.failed)} did not leave` : null,
            `last ${at(c.lastAt)}`,
          ]
            .filter((x) => x !== null)
            .join(', '),
        }))}
        empty="Nothing was sent"
      />
      {more}
    </Section>
  )
}

const GRID = cn(
  'grid grid-cols-[minmax(0,1.4fr)_minmax(0,1fr)_130px_90px] items-center gap-x-6',
  'max-rail:grid-cols-[minmax(0,1fr)_auto] max-rail:gap-x-3',
)
const WIDE = 'max-rail:hidden'

export function Sent({
  log,
  failing,
  at,
}: {
  log: RelayLog
  failing: boolean
  at: (ms: number) => string
}) {
  const bad = log.deliveries.filter((x) => !x.ok)
  const [which, setWhich] = useState<'all' | 'failed'>('all')
  const { shown, more } = useCut(which === 'all' ? log.deliveries : bad, 10)
  return (
    <Section
      title="Sent lately"
      aside={
        bad.length === 0 ? undefined : (
          <Segmented
            label="Which mails"
            value={which}
            onChange={setWhich}
            options={[
              { value: 'all', label: 'All', count: log.deliveries.length },
              { value: 'failed', label: 'Did not leave', count: bad.length },
            ]}
          />
        )
      }
    >
      <ul className={TABLE} aria-label="Sent lately">
        <li aria-hidden="true" className={cn(GRID, TABLE_HEAD)}>
          <span>About</span>
          <span className={WIDE}>To</span>
          <span className={WIDE}>When</span>
          <span className="text-right">It</span>
        </li>
        {shown.map((x, i) => (
          <Delivery
            key={`${String(x.at)} ${x.unit} ${String(i)}`}
            x={x}
            when={at(x.at)}
            bad={failing && x === bad[0]}
          />
        ))}
      </ul>
      {more}
    </Section>
  )
}

function Delivery({ x, when, bad }: { x: RelayDelivery; when: string; bad: boolean }) {
  const to = x.recipients.join(', ')
  const said = x.smtpMessage ?? (x.smtpStatus === null ? null : String(x.smtpStatus))
  return (
    <li className={cn(GRID, TABLE_ROW, 'py-2')} title={x.unit}>
      <span className="min-w-0">
        <span className={cn(CELL_NAME, 'block truncate')}>{about(x)}</span>
        <span className={cn(CELL_SUB, 'hidden truncate max-rail:block')}>{when}</span>
        {x.error !== null ? (
          <span className="block text-muted-foreground text-note wrap-anywhere">{x.error}</span>
        ) : (
          said !== null && (
            <span className={cn(CELL_SUB, 'block truncate')} title={said}>
              {said}
            </span>
          )
        )}
      </span>
      <span className={cn('min-w-0', WIDE)}>
        <span className={cn(CELL_QUIET, 'block truncate')} title={to}>
          {to === '' ? DASH : to}
        </span>
        {x.bytes !== null && <span className={cn(CELL_SUB, 'block')}>{bytes(x.bytes)}</span>}
      </span>
      <span className={cn(CELL_QUIET, WIDE)}>{when}</span>
      <span className="text-right">
        {x.ok ? (
          <span className={CELL_QUIET}>Left</span>
        ) : (
          <Chip tone={bad ? 'bad' : 'warn'} title={x.exitCode}>
            Did not
          </Chip>
        )}
      </span>
    </li>
  )
}
