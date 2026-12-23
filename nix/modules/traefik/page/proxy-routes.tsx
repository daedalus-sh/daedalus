import { Segmented } from '@daedalus/ui/components/controls'
import { Find, useCut } from '@daedalus/ui/components/cut'
import { Face } from '@daedalus/ui/components/home/rows'
import { useAddress } from '@daedalus/ui/components/server/addresses'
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
import { Chip, Section } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { DASH, num } from '@daedalus/ui/lib/format'
import { stripBaseDomain } from '@daedalus/ui/lib/site'
import { useSite } from '@daedalus/ui/lib/site-context'
import { Globe } from 'lucide-react'
import { useState } from 'react'
import type { ProxyData } from './network.proxy.page'

type Route = ProxyData['routes'][number]

const SIGN_IN: Record<Route['protection'], string> = {
  gate: 'Pocket ID, before it',
  client: 'Pocket ID, in it',
  app: 'Its own, or none',
}

const GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1.5fr)_6rem_minmax(0,1.1fr)_minmax(0,1.1fr)_5.5rem]',
  '@max-[48rem]/table:grid-cols-[minmax(0,1fr)_auto] @max-[48rem]/table:gap-x-3',
)
const WIDE = '@max-[48rem]/table:hidden'

type Show = 'all' | 'web' | 'home' | 'off'

/** Every address: who can open it, where one signs in, and how much it is asked. */
export function Addresses({ d }: { d: ProxyData }) {
  const site = useSite()
  const who = useAddress()
  const [q, setQ] = useState('')
  const [show, setShow] = useState<Show>('all')
  const by: Record<Show, Route[]> = {
    all: d.routes,
    web: d.routes.filter((r) => r.remote),
    home: d.routes.filter((r) => !r.remote),
    off: d.routes.filter((r) => r.disabled),
  }
  const word = q.trim().toLowerCase()
  const rows = (word === '' ? by[show] : d.routes)
    .filter((r) => r.host.includes(word))
    .sort(
      (a, b) => Number(b.disabled) - Number(a.disabled) || (b.requests ?? -1) - (a.requests ?? -1),
    )
  const { shown, more } = useCut(rows, 12, word !== '')
  return (
    <Section
      title="Every address"
      aside={<Find value={q} onChange={setQ} label="Find an address" />}
    >
      <Segmented
        value={show}
        onChange={setShow}
        label="Who can open it"
        className="mb-3.5 self-start"
        options={[
          { value: 'all', label: 'All', count: by.all.length },
          { value: 'web', label: 'Anyone', count: by.web.length },
          { value: 'home', label: 'At home', count: by.home.length },
          ...(by.off.length > 0 || show === 'off'
            ? [{ value: 'off' as const, label: 'Turned off', count: by.off.length }]
            : []),
        ]}
      />
      <ul className={TABLE} aria-label="Every address">
        <li className={cn(GRID, TABLE_HEAD)}>
          <span>Address</span>
          <span className={WIDE}>Opens for</span>
          <span className={WIDE}>Sign-in</span>
          <span className={WIDE}>Steps before it</span>
          <span className="text-right">{`${num(d.windowDays)} days`}</span>
        </li>
        {rows.length === 0 && <li className={TABLE_EMPTY}>No address like that</li>}
        {shown.map((r) => (
          <li key={r.host} className={cn(GRID, TABLE_ROW)}>
            <span className="flex min-w-0 items-center gap-3">
              <Face owner={who(r.host).owner} icon={Globe} size={28} />
              <span className="flex min-w-0 flex-col">
                <span className="flex min-w-0 items-center gap-2">
                  <span className={CELL_NAME} title={r.host}>
                    {stripBaseDomain(site, r.host)}
                  </span>
                  {r.disabled && <Chip tone="bad">Turned off</Chip>}
                </span>
                <span className={cn(CELL_SUB, 'hidden @max-[48rem]/table:block')}>
                  {[r.remote ? 'Anyone' : 'At home', SIGN_IN[r.protection]].join(' · ')}
                </span>
              </span>
            </span>
            <span className={cn(CELL_QUIET, WIDE)}>{r.remote ? 'Anyone' : 'At home'}</span>
            <span className={cn(CELL_QUIET, WIDE)}>{SIGN_IN[r.protection]}</span>
            <span className={cn(CELL_MONO, WIDE, 'truncate')} title={r.via ?? undefined}>
              {r.via ?? DASH}
            </span>
            {/* Not counted is not 0. */}
            <span className="text-right tabular-nums">
              {r.requests === null ? DASH : num(r.requests)}
            </span>
          </li>
        ))}
      </ul>
      {more}
      <p className="explain">
        "Pocket ID, before it": nobody reaches the app without having signed in. "Pocket ID, in it":
        the app sends you there itself. "Its own, or none": the app decides. This is what the web
        door has set up, not what was asked of it.
      </p>
    </Section>
  )
}
