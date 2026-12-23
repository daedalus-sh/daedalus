import { createFileRoute, Link } from '@tanstack/react-router'
import { ChevronRight } from 'lucide-react'
import { AppIcon } from '../components/controls'
import { GuardedAwait } from '../components/error'
import { OutIcon } from '../components/out-icon'
import { PlaceHead } from '../components/place-head'
import { problemsOf } from '../components/shell/dots'
import { rootOf } from '../components/shell/open'
import { useBadges } from '../components/shell/use-badges'
import { useModules } from '../components/tab-status'
import { Board, Dot } from '../components/viz'
import { pagesOf } from '../lib/places'
import { fetchApps } from '../server/registry'

// Home: whether anything needs a look, and the way into each app.

export const Route = createFileRoute('/')({
  loader: () => ({ list: fetchApps() }),
  component: Home,
})

const TILES =
  'm-0 grid list-none grid-cols-4 gap-3 p-0 @max-[56rem]/page:grid-cols-3 @max-[40rem]/page:grid-cols-2'
const TILE =
  'flex h-[68px] min-w-0 items-center gap-3 rounded-2xl bg-raised px-4 text-body font-semibold text-foreground no-underline hover:bg-lifted hover:no-underline'

function Home() {
  const { list } = Route.useLoaderData()
  const modules = useModules()
  const badges = useBadges()
  const problems = problemsOf(badges)
  const n = problems.length
  return (
    <>
      <PlaceHead page="/">
        {badges === null
          ? 'Looking…'
          : n === 0
            ? 'Everything is fine.'
            : `${String(n)} ${n === 1 ? 'thing needs' : 'things need'} a look.`}
      </PlaceHead>
      <div className="flex flex-col gap-11">
        {n > 0 && (
          <ul className="m-0 list-none rounded-2xl bg-raised px-4.5 py-0.5">
            {problems.map((p) => {
              const page = pagesOf(p.item, modules).find((x) => x.key.startsWith(p.id))
              return (
                <li key={p.id} className="border-input border-t first:border-t-0">
                  <Link
                    {...(page ?? rootOf(p.place, modules)).to}
                    data-row=""
                    className="flex min-h-14 items-center gap-3 py-3 text-foreground no-underline hover:no-underline"
                  >
                    <Dot state={p.tone} />
                    <span className="min-w-0 flex-1">
                      <b className="block text-state font-bold">{p.item.label}</b>
                      <span className="text-ui text-muted-foreground">{p.label}</span>
                    </span>
                    <ChevronRight className="size-4 flex-none text-faint" />
                  </Link>
                </li>
              )
            })}
          </ul>
        )}
        <Board title="Your apps">
          <GuardedAwait
            resetKey="home"
            slot="apps"
            promise={list}
            fallback={<div className="h-[68px]" />}
          >
            {(d) => (
              <ul className={TILES}>
                {d.apps
                  .filter((a) => !a.managedInNix)
                  .map((a) => {
                    const face = (
                      <>
                        <AppIcon name={a.name} hasIcon={a.hasIcon} size={32} />
                        <span className="min-w-0 truncate">{a.name}</span>
                      </>
                    )
                    return (
                      <li key={a.name}>
                        {a.stage === 'off' || a.isNew ? (
                          <Link
                            to="/apps/$name"
                            params={{ name: a.name }}
                            search={{ tab: 'overview' }}
                            className={TILE}
                          >
                            {face}
                          </Link>
                        ) : (
                          <a
                            href={`https://${a.hostname}`}
                            target="_blank"
                            rel="noreferrer"
                            className={TILE}
                          >
                            {face}
                            <OutIcon className="ml-auto" />
                          </a>
                        )}
                      </li>
                    )
                  })}
              </ul>
            )}
          </GuardedAwait>
        </Board>
      </div>
    </>
  )
}
