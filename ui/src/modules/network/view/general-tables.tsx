import { useCut } from '../../../components/cut'
import { Section } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { bytes, compact, num, pct } from '../../../lib/format'
import type { General } from './general'
import { DottedName } from './shared'

const LINE = 'grid gap-y-1 py-2 text-ui'

/** Who moves the bytes, in and out together: a service that only sends does not sort below one that does half of both. */
export function Movers({ rows }: { rows: General['services'] }) {
  const { shown, more } = useCut(rows, 8)
  const top = Math.max(...rows.map((r) => r.in + r.out), 1)
  const all = rows.reduce((n, r) => n + r.in + r.out, 0)
  return (
    <Section title="Who uses it" aside={`${bytes(all)} in a day`}>
      <p className="explain m-0 text-muted-foreground text-note">
        Counted inside each service. What shares an exit is counted together under Gluetun, and what
        uses the server’s own network is not counted apart.
      </p>
      <div>
        <ul className="-my-2 m-0 list-none p-0" aria-label="Traffic by service">
          {rows.length === 0 && (
            <li className={cn(LINE, 'text-muted-foreground')}>Nothing was counted yet.</li>
          )}
          {shown.map((r) => (
            <li
              key={r.name}
              className={LINE}
              title={`${bytes(r.in)} received, ${bytes(r.out)} sent`}
            >
              <span className="flex items-baseline justify-between gap-3">
                <span className="truncate">{r.name}</span>
                <span className="flex-none tabular-nums">
                  <span className="mr-3 text-muted-foreground text-note max-rail:hidden">
                    {`${bytes(r.in)} in, ${bytes(r.out)} out`}
                  </span>
                  {bytes(r.in + r.out)}
                </span>
              </span>
              <span className="flex h-[3px] overflow-hidden rounded-full bg-raised">
                <span
                  className="bg-foreground"
                  style={{ width: `${String((r.in / top) * 100)}%` }}
                />
                <span
                  className="bg-(--chart-1)"
                  style={{ width: `${String((r.out / top) * 100)}%` }}
                />
              </span>
            </li>
          ))}
        </ul>
        {more}
      </div>
    </Section>
  )
}

export function AskedNames({ dns }: { dns: General['dns'] }) {
  const { shown, more } = useCut(dns.topDomains, 8)
  const top = Math.max(...dns.topDomains.map((d) => d.value), 1)
  return (
    <Section title="Names asked most" aside={`${compact(dns.queries)} in a day`}>
      <p className="explain m-0 text-muted-foreground text-note">
        {dns.fromBox === null || dns.queries === null
          ? 'Most of it is the server itself, not the devices at home.'
          : `${pct((dns.fromBox / dns.queries) * 100)} of it is the server itself: every service here asks through it, so they are counted as one.`}
      </p>
      <div>
        <ul className="-my-2 m-0 list-none p-0" aria-label="Names asked most">
          {dns.topDomains.length === 0 && (
            <li className={cn(LINE, 'text-muted-foreground')}>No name was asked yet.</li>
          )}
          {shown.map((d) => (
            <li key={d.label} className={LINE}>
              <span className="flex items-baseline justify-between gap-3">
                <span className="min-w-0">
                  <DottedName name={d.label} />
                </span>
                <span className="flex-none tabular-nums">{num(d.value)}</span>
              </span>
              <span className="flex h-[3px] overflow-hidden rounded-full bg-raised">
                <span
                  className="bg-foreground"
                  style={{ width: `${String((d.value / top) * 100)}%` }}
                />
              </span>
            </li>
          ))}
        </ul>
        {more}
      </div>
    </Section>
  )
}
