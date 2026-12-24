import { createFileRoute, Link } from '@tanstack/react-router'
import { ChevronRight } from 'lucide-react'
import { GuardedAwait } from '../components/error'
import { Computers } from '../components/home/computers'
import { LatelyRows } from '../components/home/lately'
import { Maze, mazeOf } from '../components/home/maze'
import { Now } from '../components/home/now'
import { ProblemBox } from '../components/home/problems'
import { useActivity, useVerdict, useWaiting } from '../components/home/reads'
import { AllLink, NoRows } from '../components/home/rows'
import { WaitingRows } from '../components/home/waiting'
import { YourApps } from '../components/home/your-apps'
import { PlaceHead } from '../components/place-head'
import { useNow } from '../components/poll'
import { Coming, Together } from '../components/together'
import { EMPTY } from '../components/tokens'
import { Section } from '../components/viz'
import { useLink } from '../lib/client/link'
import { told, whenOf } from '../lib/home'
import { fetchModuleSwitches } from '../server/modules'
import { fetchApps } from '../server/registry'

// Home: whether everything is fine, what is on, the way into each app, what waits for the owner and
// what happened.

export const Route = createFileRoute('/')({
  loader: () => ({ apps: Promise.all([fetchApps(), fetchModuleSwitches()]) }),
  component: Home,
})

const FEW_ROWS = 5

function Home() {
  const { apps } = Route.useLoaderData()
  const { at } = useLink()
  const { value: verdict, failed } = useVerdict()
  const away = at === 'away'
  return (
    <>
      <PlaceHead
        page="/"
        mark={
          (verdict !== null || away) && (
            <Maze
              key={away ? 'away' : verdict?.home.status}
              state={away || verdict === null ? 'away' : mazeOf(verdict.home.status)}
            />
          )
        }
      >
        {verdict === null ? (
          failed ? (
            'How everything is could not be read now.'
          ) : (
            'Looking…'
          )
        ) : (
          <Link
            to="/problems"
            data-verdict={verdict.home.status}
            className="relative text-balance text-muted-foreground no-underline before:absolute before:-inset-x-2 before:-inset-y-2.5 hover:text-foreground hover:no-underline"
          >
            {away && 'Last known: '}
            {verdict.home.says.slice(0, verdict.home.says.lastIndexOf(' ') + 1)}
            {/* The mark stays with the last word. */}
            <span className="whitespace-nowrap">
              {verdict.home.says.slice(verdict.home.says.lastIndexOf(' ') + 1)}
              <ChevronRight
                aria-hidden="true"
                className="ml-1 inline size-4 align-[-0.15em] text-faint"
              />
            </span>
          </Link>
        )}
      </PlaceHead>
      <Together>
        <div className="flex flex-col gap-11">
          {verdict === null && !failed && <Coming />}
          {verdict !== null && verdict.home.concerns.length > 0 && (
            <div className="-mt-4" data-place="home#How everything is">
              <ProblemBox verdict={verdict} />
            </div>
          )}
          {!away && <Now />}
          <GuardedAwait
            resetKey="home"
            slot="apps"
            promise={apps}
            fallback={<div className="h-[174px]" />}
          >
            {([list, switches]) => <YourApps list={list} switches={switches} />}
          </GuardedAwait>
          <div className="grid grid-cols-2 gap-x-16 gap-y-11 @max-[56rem]/page:grid-cols-1">
            <WaitingPart />
            <LatelyPart />
          </div>
          {verdict !== null && <Computers computers={verdict.computers} />}
        </div>
      </Together>
    </>
  )
}

function WaitingPart() {
  const { value, failed } = useWaiting()
  const things = value?.things ?? []
  return (
    <Section
      title="Waiting for you"
      place="home#Waiting for you"
      aside={<AllLink to={{ to: '/waiting' }}>Show all</AllLink>}
    >
      {value === null ? (
        <NoRows failed={failed} />
      ) : things.length === 0 ? (
        <p className={EMPTY}>Nothing waits for you.</p>
      ) : (
        <WaitingRows things={things.slice(0, FEW_ROWS)} />
      )}
    </Section>
  )
}

function LatelyPart() {
  const { value, failed } = useActivity()
  const now = useNow(false) ?? Date.now()
  const events = told(value?.events ?? [])
  return (
    <Section
      title="Lately"
      place="home#Lately"
      aside={<AllLink to={{ to: '/lately' }}>Show all</AllLink>}
    >
      {value === null ? (
        <NoRows failed={failed} />
      ) : events.length === 0 ? (
        <p className={EMPTY}>Nothing has happened yet.</p>
      ) : (
        <LatelyRows events={events.slice(0, FEW_ROWS)} when={(t) => whenOf(t, now)} />
      )}
    </Section>
  )
}
