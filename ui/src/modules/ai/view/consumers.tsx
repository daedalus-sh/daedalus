import { Bot, KeyRound } from 'lucide-react'
import { Face, Row, Rows } from '../../../components/home/rows'
import { PageState } from '../../../components/parts'
import { useAddress } from '../../../components/server/addresses'
import { EMPTY } from '../../../components/tokens'
import { Dot, Section } from '../../../components/viz'
import { num } from '../../../lib/format'
import type { ConsumersData } from '../data/consumers'

// Server › AI › Who can ask: each app that holds a key of its own, the way to its page. A service that
// one of the server's modules brings draws its part under this (D19).

export function ConsumersView({ data }: { data: ConsumersData }) {
  const who = useAddress()
  const n = data.apps.length + data.agents.length
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={n === 0 ? 'off' : 'ok'} />
          {n === 0
            ? 'No app has a key'
            : `${num(n)} ${n === 1 ? 'app has a key' : 'apps have a key'}`}
        </span>
      </PageState>
      <Section title="Apps with a key">
        {n === 0 ? (
          <p className={EMPTY}>No app here asked for one.</p>
        ) : (
          <Rows label="Apps with a key">
            {data.agents.map((a) => (
              <Row
                key={a.tab}
                to={{ to: '/services/$id', params: { id: a.tab } }}
                face={<Face owner={who(a.tab).owner} icon={Bot} />}
                name={a.name}
                what="Has a key made in LiteLLM"
              />
            ))}
            {data.apps.map((a) => (
              <Row
                key={a.name}
                to={{ to: '/apps/$name', params: { name: a.name }, search: { tab: 'overview' } }}
                face={<Face owner={{ kind: 'app', id: a.name, name: a.name }} icon={KeyRound} />}
                name={a.name}
                what="Gets its key each time it starts"
              />
            ))}
          </Rows>
        )}
        <p className="explain">
          Every app has a key of its own, made here and changed with the app. LiteLLM says which
          models a key can ask for, and Requests shows who really asked.
        </p>
      </Section>
    </>
  )
}
