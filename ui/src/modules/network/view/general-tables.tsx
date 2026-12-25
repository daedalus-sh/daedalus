import { useCut } from '../../../components/cut'
import { BarList, Section } from '../../../components/viz'
import { called } from '../../../lib/called'
import { bytes, compact, pct } from '../../../lib/format'
import type { General } from './general'

/** Who moves the bytes, in and out together: a service that only sends does not sort below one that does half of both. */
export function Movers({ rows }: { rows: General['services'] }) {
  const { shown, more } = useCut(rows, 8)
  const all = rows.reduce((n, r) => n + r.in + r.out, 0)
  return (
    <Section title="Who uses it" aside={`${bytes(all)} in a day`}>
      <div>
        <BarList
          items={shown.map((r) => ({
            label: called(r.name),
            value: r.in + r.out,
            display: `${bytes(r.in)} in, ${bytes(r.out)} out`,
          }))}
          empty="Nothing was counted yet"
        />
        {more}
      </div>
      <p className="explain">
        Counted inside each app. What shares an exit is counted together under Gluetun, and what
        uses your home’s own network is not counted apart.
      </p>
    </Section>
  )
}

export function AskedNames({ dns }: { dns: General['dns'] }) {
  const { shown, more } = useCut(dns.topDomains, 8)
  return (
    <Section title="Names asked most" aside={`${compact(dns.queries)} in a day`}>
      <div>
        <BarList items={shown} empty="No name was asked yet" />
        {more}
      </div>
      <p className="explain">
        {dns.fromBox === null || dns.queries === null
          ? 'Most of it is the home computer itself, not the phones and computers at home.'
          : `${pct((dns.fromBox / dns.queries) * 100)} of it is the home computer itself: every app here asks through it, so they are counted as one.`}
      </p>
    </Section>
  )
}
