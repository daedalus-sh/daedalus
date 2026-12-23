import { Segmented } from '@daedalus/ui/components/controls'
import { Find, useCut } from '@daedalus/ui/components/cut'
import {
  CELL_MONO,
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW,
} from '@daedalus/ui/components/table'
import { Dot, Section } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { DASH, num, since } from '@daedalus/ui/lib/format'
import { useState } from 'react'
import type { Zone } from './dns-zone'

// Every record of the domain in one list. What a rule does not cover is here too, as "Other".

type For = 'here' | 'mail' | 'elsewhere' | 'left' | 'other'
type Line = {
  key: string
  short: string
  type: string
  to: string
  use: For
  note?: string
  changedAgo: number | null
}

const WORD: Record<For, string> = {
  here: 'This server',
  mail: 'Mail',
  elsewhere: 'Elsewhere',
  left: 'Left over',
  other: 'Other',
}

function linesOf(d: Zone): Line[] {
  const of = (use: For, list: Zone['elsewhere']): Line[] =>
    list.map((r, i) => ({
      // The same record can be there twice, and is then two lines.
      key: `${use}-${r.fqdn}-${r.type}-${r.content}-${String(i)}`,
      short: r.short,
      type: r.type,
      to: r.content,
      use,
      ...(r.comment === null ? {} : { note: r.comment }),
      changedAgo: r.changedAgo,
    }))
  return [
    ...d.names.map((n) => ({
      key: `here-${n.fqdn}`,
      short: n.short,
      type: n.away === 'tunnel' ? 'CNAME' : 'A',
      to: n.away === 'tunnel' ? 'The Cloudflare tunnel' : 'The address of the house',
      use: 'here' as const,
      note: [
        n.proxied ? 'Cloudflare stands in front of it' : 'Its address is shown to everybody',
        n.atHome ? 'answered directly at home' : 'also asked outside at home',
        ...(n.managed ? [] : ['made by hand']),
      ].join(', '),
      changedAgo: n.changedAgo,
    })),
    ...d.mail.flatMap((m) => of('mail', m.records)),
    ...of('elsewhere', d.elsewhere),
    ...of('left', d.leftovers),
    ...of('other', d.unclassified),
  ]
}

const GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1fr)_4.5rem_minmax(0,1.4fr)_7rem_6rem]',
  '@max-[44rem]/table:grid-cols-[minmax(0,1fr)_auto] @max-[44rem]/table:gap-x-3',
)
const WIDE = '@max-[44rem]/table:hidden'
const first = (l: Line) => (l.use === 'other' ? 0 : l.use === 'left' ? 1 : 2)

export function Records({ d }: { d: Zone }) {
  const [q, setQ] = useState('')
  const [show, setShow] = useState<'all' | For>('all')
  const all = linesOf(d)
  const word = q.trim().toLowerCase()
  const rows = all
    .filter((l) => word !== '' || show === 'all' || l.use === show)
    .filter((l) => `${l.short} ${l.type} ${l.to}`.toLowerCase().includes(word))
    .sort((a, b) => first(a) - first(b) || (a.changedAgo ?? 1e12) - (b.changedAgo ?? 1e12))
  const { shown, more } = useCut(rows, 12, word !== '')
  const missing = d.tally.total === null ? 0 : d.tally.total - all.length
  return (
    <Section title="Every record" aside={<Find value={q} onChange={setQ} label="Find a record" />}>
      <Segmented
        value={show}
        onChange={setShow}
        label="Which records"
        className="mb-3.5 self-start"
        options={[
          { value: 'all', label: 'All', count: all.length },
          ...(Object.keys(WORD) as For[])
            .map((k) => ({
              value: k,
              label: WORD[k],
              count: all.filter((l) => l.use === k).length,
            }))
            .filter((o) => o.count > 0 || o.value === show),
        ]}
      />
      <ul className={TABLE} aria-label="Every record">
        <li className={cn(GRID, TABLE_HEAD)}>
          <span>Name</span>
          <span className={WIDE}>Kind</span>
          <span className={WIDE}>Leads to</span>
          <span className={WIDE}>For</span>
          <span className="text-right">Changed</span>
        </li>
        {rows.length === 0 && (
          <li className={TABLE_EMPTY}>
            {d.tally.total === null ? 'This could not be read now' : 'No record like that'}
          </li>
        )}
        {shown.map((l) => (
          <li key={l.key} className={cn(GRID, TABLE_ROW)} title={l.note}>
            <span className="flex min-w-0 flex-col">
              <span className={CELL_NAME}>{l.short}</span>
              <span className={cn(CELL_SUB, 'hidden @max-[44rem]/table:block')}>
                {`${WORD[l.use]} · ${l.type} · ${l.to}`}
              </span>
            </span>
            <span className={cn(CELL_QUIET, WIDE)}>{l.type}</span>
            <span
              className={cn(l.use === 'here' ? CELL_QUIET : CELL_MONO, WIDE, 'truncate')}
              title={l.to}
            >
              {l.to}
            </span>
            <span className={cn(CELL_QUIET, WIDE)}>
              <span className="inline-flex items-center gap-2">
                {(l.use === 'left' || l.use === 'other') && <Dot state="warn" />}
                {WORD[l.use]}
              </span>
            </span>
            <span className={cn(CELL_QUIET, 'text-right')}>
              {l.changedAgo === null ? DASH : since(l.changedAgo)}
            </span>
          </li>
        ))}
      </ul>
      {more}
      {missing > 0 && (
        <p className="m-0 mt-3 text-muted-foreground text-ui">
          {`Cloudflare counts ${num(missing)} more than are shown here.`}
        </p>
      )}
      <div className="explain">
        <p className="m-0">
          Left over: written while a certificate was made, and never taken away. It proves nothing
          and can be removed at Cloudflare.
        </p>
        <p className="m-0 mt-2">
          {`${num(d.lanOnly)} names more are only at home: nobody outside is told of them. Cloudflare says when a record was changed, not what it was before.`}
        </p>
      </div>
    </Section>
  )
}
