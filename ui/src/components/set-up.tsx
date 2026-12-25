import { type ReactNode, useEffect, useState } from 'react'
import type { Look, Part, Thing } from '../host/controller/generated'
import { countWords, emptyWords, reachWords, sorted, whoseWords } from '../lib/setup'
import { Details, Fold, type LineRow, Lines, Nothing, Wrong } from './device/kit'
import { Subjects } from './device/waiting'
import { Button } from './ui/button'

// What a computer has set up, whoever did it. Read when the page opens and when asked again, never
// on a clock, and nothing of it is kept.

export function SetUp({ look, off }: { look: () => Promise<Look>; off: ReactNode }) {
  const [asked, setAsked] = useState(0)
  const [said, setSaid] = useState<Look | 'failed' | null>(null)
  // biome-ignore lint/correctness/useExhaustiveDependencies: read once for each time it is asked.
  useEffect(() => {
    let gone = false
    look().then(
      (x) => gone || setSaid(x),
      () => gone || setSaid('failed'),
    )
    return () => {
      gone = true
    }
  }, [asked])
  if (said === null) return <Subjects of={[5, 2, 3]} />
  const again = (
    <Button
      variant="outline"
      onClick={() => {
        setSaid(null)
        setAsked(asked + 1)
      }}
    >
      Look again
    </Button>
  )
  if (said === 'failed')
    return (
      <Alone again={again}>
        <Wrong>What is set up could not be read now.</Wrong>
      </Alone>
    )
  if (said.state === 'off') return <Nothing>{off}</Nothing>
  if (said.state === 'older')
    return <Nothing>Its Daedalus is too old to say this. It can once it is updated.</Nothing>
  if (said.state === 'away')
    return (
      <Alone again={again}>
        <Nothing>
          It is asleep, off, or cannot reach your home. This is read from the computer itself and
          kept nowhere, so it shows when it is back.
        </Nothing>
      </Alone>
    )
  return (
    <div>
      {said.parts.map((p) => (
        <Kind key={p.id} part={p} />
      ))}
      <div className="mt-2 flex flex-wrap items-center justify-between gap-x-6 gap-y-3 border-border border-t pt-6">
        <p className="m-0 max-w-[56ch] text-ui text-muted-foreground">
          This is what the computer itself tells. What your router lets in from the internet it does
          not know.
        </p>
        {again}
      </div>
    </div>
  )
}

const Alone = ({ again, children }: { again: ReactNode; children: ReactNode }) => (
  <div className="flex flex-col items-start gap-4">
    {children}
    {again}
  </div>
)

function Kind({ part }: { part: Part }) {
  const { first, rest, title } = sorted(part)
  const empty = emptyWords(part)
  return (
    <Details title={part.name} place={`setup#${part.id}`} note={countWords(part)}>
      {empty !== null && <Nothing>{empty}</Nothing>}
      {first.length > 0 && <Lines rows={first.map(row)} />}
      {rest.length > 0 && (
        <Fold title={title}>
          <Lines rows={rest.map(row)} />
        </Fold>
      )}
      {part.more > 0 && <Nothing>{`${String(part.more)} more, too many to list.`}</Nothing>}
      {part.untold.map((x) => (
        <p key={x} className="m-0 text-ui text-muted-foreground">
          {x}
        </p>
      ))}
    </Details>
  )
}

const row = (t: Thing, i: number): LineRow => ({
  id: String(i),
  k: t.what,
  v: t.wrong === null ? reachWords(t.reach) : <span className="text-danger-ink">{t.wrong}</span>,
  sub: [whoseWords(t.whose), ...t.notes].join('. '),
})
