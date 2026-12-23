import { Face, Row, Rows } from '@daedalus/ui/components/home/rows'
import { BarList, Dot, Facts, Section } from '@daedalus/ui/components/viz'
import { compact, ms, num, pct, since, until } from '@daedalus/ui/lib/format'
import { Lock } from 'lucide-react'
import { useState } from 'react'
import type { ProxyData } from './network.proxy.page'

type D = { d: ProxyData }

const CLASS = [
  { c: '2', label: 'Answered' },
  { c: '3', label: 'Sent on to another page' },
  { c: '4', label: 'Refused or not found' },
  { c: '5', label: 'Failed' },
  // The visitor left before there was an answer: nobody's fault.
  { c: '0', label: 'Left before the answer' },
] as const

const MEANS: Record<string, string> = {
  '0': 'No answer',
  '200': 'Fine',
  '201': 'Made',
  '202': 'Accepted',
  '204': 'Fine, nothing to say',
  '206': 'A part',
  '301': 'Moved for good',
  '302': 'Sent on',
  '303': 'Sent on',
  '304': 'Not changed',
  '307': 'Sent on',
  '308': 'Moved for good',
  '400': 'Not understood',
  '401': 'Not signed in',
  '403': 'Not allowed',
  '404': 'Not found',
  '405': 'Not possible',
  '409': 'In conflict',
  '429': 'Too many',
  '499': 'Left early',
  '500': 'Broke',
  '502': 'App not there',
  '503': 'Not ready',
  '504': 'Too slow',
}

/** How requests ended in a day: the kinds, and each code on request. */
export function Answers({ d }: D) {
  const [each, setEach] = useState(false)
  const codes = d.traffic.byCode
  const kinds = CLASS.map((k) => ({
    ...k,
    value: codes.filter((x) => x.label.startsWith(k.c)).reduce((n, x) => n + x.value, 0),
  })).filter((k) => k.value > 0)
  return (
    <Section
      title="How they ended"
      aside={
        codes.length === 0 ? undefined : (
          <button
            type="button"
            aria-pressed={each}
            className="relative cursor-pointer border-0 bg-transparent p-0 font-medium text-muted-foreground text-ui before:absolute before:-inset-x-2 before:-inset-y-3 hover:text-foreground"
            onClick={() => setEach(!each)}
          >
            {each ? 'In short' : 'Every code'}
          </button>
        )
      }
    >
      <BarList
        items={
          each
            ? codes.map((x) => ({
                label: x.label === '0' ? 'No answer' : `${x.label} ${MEANS[x.label] ?? ''}`.trim(),
                value: x.value,
                display: num(x.value),
                ...(x.label.startsWith('5') ? { tone: 'bad' as const } : {}),
              }))
            : kinds.map((k) => ({
                label: k.label,
                value: k.value,
                display: num(k.value),
                ...(k.c === '5' ? { tone: 'bad' as const } : {}),
              }))
        }
        empty="Nothing in a day"
      />
      <p className="explain">
        In the last day. "Refused" is most often the sign-in doing its work: a request came without
        one.
      </p>
    </Section>
  )
}

export function Busiest({ d }: D) {
  return (
    <Section title="Busiest now">
      <BarList
        items={d.traffic.byService.map((s) => ({
          label: s.label,
          value: s.value,
          display: `${num(s.value, 1)} a minute`,
        }))}
        empty="Nothing in the last hour"
      />
    </Section>
  )
}

const DOOR: Record<string, string> = { websecure: 'From home', cfweb: 'From the internet' }

export function Door({ d }: D) {
  const { traffic, counts } = d
  return (
    <Section title="The web door">
      <Facts
        list
        rows={[
          ...traffic.byEntrypoint.map((e) => ({
            k: `${DOOR[e.label] ?? e.label}, ${num(d.windowDays)} days`,
            v: compact(e.value),
          })),
          { k: 'Connections open now', v: num(traffic.open) },
          { k: 'Nearly every answer within', v: ms(traffic.p95Ms) },
          { k: 'Running for', v: until(d.upSeconds) },
          { k: 'Its settings were read', v: since(d.config.reloadedAgo) },
          { k: 'Read again since it started', v: num(d.config.reloads) },
          {
            k: 'Ways through, services, steps',
            v: `${num(counts.routers)}, ${num(counts.services)}, ${num(counts.middlewares)}`,
          },
          ...d.tls.map((t) => ({
            k: `Encrypted with TLS ${t.version}`,
            v: pct(t.share, t.share > 99 ? 0 : 1),
          })),
        ]}
      />
      <p className="explain">95 of 100 answers are faster. It is the app that takes the time.</p>
    </Section>
  )
}

export function Certificates({ d }: D) {
  return (
    <Section title="Certificates">
      {d.certs.length === 0 ? (
        <p className="m-0 text-muted-foreground text-ui">There is none.</p>
      ) : (
        <Rows label="Certificates">
          {d.certs.map((c) => (
            <Row
              key={c.cn}
              face={<Face icon={Lock} />}
              name={c.cn}
              what={
                c.covers === 0
                  ? 'Not used by any address'
                  : `For ${num(c.covers)} of ${num(d.routes.length)} addresses: ${c.sans.join(', ')}`
              }
              value={
                <>
                  {c.days < 28 && <Dot state={c.days < 14 ? 'bad' : 'warn'} />}
                  {`${num(Math.floor(c.days))} days left`}
                </>
              }
            />
          ))}
        </Rows>
      )}
      <p className="explain">
        It renews by itself 30 days before it ends, without anything open to the internet. One that
        is not used is an old one: it stays until it is taken out by hand.
      </p>
    </Section>
  )
}
