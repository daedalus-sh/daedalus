import { Ago } from '../ago'
import { gameWords } from '../this-computer/words'
import { Trend } from '../viz'
import { Details, Face } from './kit'
import { gameIcon, State } from './overview'
import { dotOf } from './runs'
import type { View } from './view'

export function Games({ v }: { v: View }) {
  const d = v.here?.c.dashboard ?? null
  if (d === null) return null
  const games = Object.entries(d.games)
  if (games.length === 0) return null
  const sent = d.traffic?.history.map((b) => b.games) ?? []
  return (
    <Details title="Games" place="device/work#Games" note="Read while you play">
      <ul className="m-0 list-none p-0">
        {games.map(([id, g]) => {
          const [tone, state] = gameWords(g)
          return (
            <li
              key={id}
              className="flex items-center gap-3.5 border-border border-t py-2.5 first:border-t-0 first:pt-0 last:pb-0"
            >
              <Face src={gameIcon(id)} />
              <span className="flex min-w-0 flex-1 flex-col">
                <b className="truncate text-body font-semibold">{g.name}</b>
                {(g.detail !== null || (g.running && g.since !== null)) && (
                  <span className="truncate text-ui text-muted-foreground">
                    {g.detail}
                    {g.running && g.since !== null && (
                      <>
                        {g.detail !== null && ', '}since <Ago at={g.since} />
                      </>
                    )}
                  </span>
                )}
              </span>
              <span className="text-ui text-muted-foreground">
                <State dot={dotOf(tone)}>{state}</State>
              </span>
            </li>
          )
        })}
      </ul>
      {sent.some((x) => x > 0) && (
        <div>
          <p className="m-0 mb-1.5 text-ui text-muted-foreground">Sent to the server</p>
          <Trend values={sent} height={48} />
        </div>
      )}
    </Details>
  )
}
