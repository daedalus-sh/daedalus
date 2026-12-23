import { Segmented } from '@daedalus/ui/components/controls'
import { Find, useCut } from '@daedalus/ui/components/cut'
import { Face, Row, Rows } from '@daedalus/ui/components/home/rows'
import { useAddress } from '@daedalus/ui/components/server/addresses'
import { Section } from '@daedalus/ui/components/viz'
import type { NetworkData } from '@daedalus/ui/modules/network/data'
import { Globe } from 'lucide-react'
import { useState } from 'react'

type Lan = Extract<NetworkData, { tab: 'dns' }>['lan']
type Show = 'all' | 'public' | 'home' | 'lost'

/** Every name that the server answers by itself: where it leads, who can open it, and what is lost. */
export function HomeNames({ lan }: { lan: Lan }) {
  const [q, setQ] = useState('')
  const [show, setShow] = useState<Show>('all')
  const who = useAddress()
  const by: Record<Show, Lan> = {
    all: lan,
    public: lan.filter((n) => n.public),
    home: lan.filter((n) => !n.public),
    lost: lan.filter((n) => n.served === false),
  }
  const word = q.trim().toLowerCase()
  const rows = (word === '' ? by[show] : lan)
    .filter((n) => n.fqdn.includes(word))
    .sort((a, b) => a.short.localeCompare(b.short))
  const { shown, more } = useCut(rows, 10, word !== '')
  return (
    <Section title="Your own names" aside={<Find value={q} onChange={setQ} label="Find a name" />}>
      <Segmented
        value={show}
        onChange={setShow}
        label="Which names"
        className="mb-3.5 self-start"
        options={[
          { value: 'all', label: 'All', count: by.all.length },
          { value: 'public', label: 'Public', count: by.public.length },
          { value: 'home', label: 'At home', count: by.home.length },
          ...(by.lost.length > 0 || show === 'lost'
            ? [{ value: 'lost' as const, label: 'No page', count: by.lost.length }]
            : []),
        ]}
      />
      {rows.length === 0 ? (
        <p className="m-0 py-3 text-muted-foreground text-ui">No name like that</p>
      ) : (
        <Rows label="Your own names">
          {shown.map((n) => (
            <Row
              key={n.fqdn}
              face={<Face owner={who(n.fqdn).owner} icon={Globe} />}
              name={n.short}
              what={n.elsewhere ? `Another computer, ${n.ip}` : 'The server'}
              value={n.served === false ? 'No page' : n.public ? 'Public' : 'At home'}
            />
          ))}
        </Rows>
      )}
      {more}
      <p className="explain">
        Each one comes with the service that owns it and goes with it. A public one also opens away
        from home. One without a page is for something else than the web, such as the VPN and games,
        or was forgotten.
      </p>
    </Section>
  )
}
