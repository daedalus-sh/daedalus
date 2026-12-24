import { createFileRoute } from '@tanstack/react-router'
import { useState } from 'react'
import { Segmented } from '../components/controls'
import { GuardedAwait } from '../components/error'
import { LatelyRows } from '../components/home/lately'
import { NoRows } from '../components/home/rows'
import { PlaceHead } from '../components/place-head'
import { useNow } from '../components/poll'
import { EMPTY } from '../components/tokens'
import { Button } from '../components/ui/button'
import { useAction } from '../components/use-action'
import { Section } from '../components/viz'
import type { Activity } from '../host/controller/generated'
import { dayOf, isTold, TOLD, type Told, timeOf, told } from '../lib/home'
import { fetchActivity } from '../server/runs'

// What happened, by day: updates, new versions of your apps, settings, restarts, computers.

const MANY = 100

export const Route = createFileRoute('/lately')({
  loader: () => ({ first: fetchActivity({ data: { limit: MANY } }) }),
  component: Lately,
})

function Lately() {
  const { first } = Route.useLoaderData()
  return (
    <>
      <PlaceHead page="/lately">
        Updates, new versions of your apps, settings and restarts
      </PlaceHead>
      <GuardedAwait resetKey="lately" promise={first} fallback={<NoRows failed={false} n={6} />}>
        {(a) => <Days key={a.checkedAt} first={a} />}
      </GuardedAwait>
    </>
  )
}

function Days({ first }: { first: Activity }) {
  const now = useNow(false) ?? Date.now()
  const [as, setAs] = useState<Told>('all')
  const [{ events, next }, set] = useState({ events: first.events, next: first.next })
  const { run, busy, error } = useAction()
  const days = new Map<string, Activity['events']>()
  for (const e of told(events).filter((x) => isTold(x, as))) {
    const d = dayOf(e.at, now)
    days.set(d, [...(days.get(d) ?? []), e])
  }
  const earlier = () => {
    if (next === null) return
    run(
      async () => {
        const more = await fetchActivity({ data: { limit: MANY, before: next } })
        set({ events: [...events, ...more.events], next: more.next })
        // Nothing changed: reading the page again would fold the older ones away.
      },
      { invalidate: false },
    )
  }
  return (
    <div className="flex flex-col gap-11">
      <Segmented
        label="Show"
        value={as}
        onChange={setAs}
        options={[...TOLD]}
        className="-mt-5 -mb-2 self-start"
      />
      {days.size === 0 && <p className={EMPTY}>Nothing of this kind yet.</p>}
      {[...days].map(([d, list]) => (
        <Section key={d} title={d} place={`home/lately#${d === 'Today' ? 'Now' : 'Earlier'}`}>
          <LatelyRows events={list} when={timeOf} full />
        </Section>
      ))}
      {first.unread.length > 0 && (
        <p className="m-0 text-muted-foreground text-ui">
          Not all of it could be read now, so something may be missing here.
        </p>
      )}
      {next !== null && (
        <div className="flex items-center gap-3">
          <Button type="button" variant="outline" disabled={busy} onClick={earlier}>
            {busy ? 'Reading…' : 'Show earlier'}
          </Button>
          {error !== null && (
            <span role="alert" className="text-danger-ink text-ui">
              {error}
            </span>
          )}
        </div>
      )}
    </div>
  )
}
