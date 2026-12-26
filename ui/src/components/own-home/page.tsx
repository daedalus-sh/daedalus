import type { ReactNode } from 'react'
import { useState } from 'react'
import type { HomeApp, OwnHome } from '../../host/controller/generated'
import { addHomeAppFn, fetchOwnHomeFn } from '../../server/home'
import { LINE, Meet, useMeeting } from '../device/manage/meet'
import { IconTile } from '../icon-tile'
import { HAS_SESSION } from '../in-browser'
import { useLiveValue } from '../poll'
import { ERROR_NOTE } from '../settings/shared'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { Elsewhere } from './elsewhere'
import { Models } from './models'
import { opensAt, sizeOf } from './words'

/** While something is on its way, and while nothing is. */
const SOON_MS = 1_500
const QUIET_MS = 15_000

export function OwnHomePage({ first }: { first: OwnHome }) {
  const [told, setTold] = useState(first)
  const home = useLiveValue(
    told,
    () => fetchOwnHomeFn(),
    (h) => (h.apps.some((a) => a.stands === 'coming') ? SOON_MS : QUIET_MS),
    () => true,
  )
  const { m, set } = useMeeting(true)
  // A server is looked at from another computer.
  const here = home.server ? home.computer : home.mac ? 'this Mac' : 'this computer'
  const Page = home.server ? 'div' : 'main'
  const runs = home.apps.some((a) => a.stands === 'runs')
  return (
    <Page
      className={
        home.server
          ? 'max-w-[42rem]'
          : 'mx-auto min-h-dvh w-full max-w-[42rem] bg-background px-6 py-14 text-foreground max-rail:px-5 max-rail:py-8'
      }
      data-place="start#Your home"
    >
      <header className="flex items-start gap-4">
        <img src="/icon.svg" alt="" className="size-12 flex-none" />
        <div className="min-w-0 flex-1">
          <h1 className="m-0 break-words text-sub">{home.computer}</h1>
          <p className="m-0 mt-1 text-body text-muted-foreground" data-only-here>
            This lives only on {here}. If it breaks, what you keep here is gone.
          </p>
        </div>
        {!home.server && (
          <Button asChild variant="outline">
            <a href="/access">You</a>
          </Button>
        )}
      </header>

      <Part title={runs ? 'Your apps' : 'Pick your first app'}>
        {home.stops !== null && <p className={ERROR_NOTE}>{home.stops}</p>}
        <ul className="m-0 list-none p-0">
          {home.apps.map((app) => (
            <AppRow key={app.id} app={app} home={home} onTold={setTold} />
          ))}
        </ul>
      </Part>

      {home.models !== null && (
        <Part title="AI models">
          <Models at={home.models} onTold={setTold} />
        </Part>
      )}

      {HAS_SESSION && (
        <Part title="On your phone">
          {m === null ? (
            <p className={LINE}>One moment</p>
          ) : m.on ? (
            <Meet now={m.now} set={set} />
          ) : (
            <p className={LINE}>
              A phone is added over the internet, and this computer does not reach it now. It is
              tried again by itself.
            </p>
          )}
        </Part>
      )}

      {HAS_SESSION && !home.server && (
        <Part title="Your other computers">
          <Elsewhere home={home} />
        </Part>
      )}
    </Page>
  )
}

const Part = ({ title, children }: { title: string; children: ReactNode }) => (
  <section className="mt-12" data-place={`start#${title}`}>
    <h2 className="m-0 mb-3 text-section">{title}</h2>
    {children}
  </section>
)

function AppRow({
  app,
  home,
  onTold,
}: {
  app: HomeApp
  home: OwnHome
  onTold: (h: OwnHome) => void
}) {
  const { run, busy, error } = useAction()
  const add = () =>
    run(() => addHomeAppFn({ data: { id: app.id } }), { invalidate: false, onDone: onTold })
  const { stands, problem } = app
  const address = opensAt(app.address, home.server, globalThis.location)
  // One try after another: what went wrong is said until the next one gets somewhere.
  const waits = stands === 'coming' && home.doing !== null
  return (
    <li
      className="flex items-center gap-4 border-border border-t py-4 first:border-t-0"
      data-app={app.id}
      data-stands={stands}
    >
      <IconTile src={`/icon-${app.id}.svg`} size={44} className="self-start" />
      <div className="min-w-0 flex-1">
        <h3 className="m-0 text-body font-semibold">{app.name}</h3>
        <p className="m-0 mt-0.5 text-pretty text-ui text-muted-foreground">{app.does}</p>
        {stands === 'offered' && (
          <p className="m-0 mt-1 text-note text-muted-foreground tabular-nums">
            {sizeOf(app.download)} to download, up to {sizeOf(app.memory)} of memory
          </p>
        )}
        {stands === 'runs' && address === null && (
          <p className="m-0 mt-1 text-note">
            It runs. Open it from Daedalus on your phone, or on a computer you added.
          </p>
        )}
        {stands === 'coming' && (problem === null || waits) && (
          <p className="m-0 mt-1 text-note" role="status">
            {home.doing ?? 'Starting'}
          </p>
        )}
        {problem !== null && !waits && (
          <p className={`${ERROR_NOTE} mt-2`}>
            {problem}
            {stands === 'coming' && ' It is tried again by itself.'}
          </p>
        )}
        {error !== null && <p className={`${ERROR_NOTE} mt-2`}>{error}</p>}
      </div>
      {stands === 'runs' ? (
        address !== null && (
          <Button asChild>
            <a href={address} target="_blank" rel="noreferrer">
              Open
            </a>
          </Button>
        )
      ) : stands === 'coming' ? (
        problem !== null &&
        !waits && (
          <Button variant="outline" disabled={busy} onClick={add}>
            Try now
          </Button>
        )
      ) : (
        <Button
          variant="outline"
          disabled={busy || problem !== null || home.stops !== null}
          onClick={add}
        >
          {busy ? 'One moment' : 'Get'}
        </Button>
      )}
    </li>
  )
}
