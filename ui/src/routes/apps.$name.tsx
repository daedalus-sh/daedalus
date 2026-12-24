import { createFileRoute, notFound } from '@tanstack/react-router'
import { AppHero } from '../components/apps/app-hero'
import { BuildNowButton } from '../components/apps/builds'
import { AppHealth } from '../components/apps/health'
import { SetupLine } from '../components/apps/setup-line'
import { later } from '../components/later'
import { Inside, PlaceHead, ThingHead } from '../components/place-head'
import type { At } from '../components/shell/open'
import { Together } from '../components/together'
import { Alert, AlertDescription, AlertTitle } from '../components/ui/alert'
import { useAction } from '../components/use-action'
// lib/access-window, NOT host/access. The window table is a value the picker
// and validateSearch both need in the browser; host/access talks to Loki and
// must never follow it there.
import { type AccessWindow, DEFAULT_WINDOW, isAccessWindow } from '../lib/access-window'
import { type AppTab, isAppTab } from '../lib/app-items'
import type { AppPatch } from '../lib/apps/replies'
import { isAppName } from '../lib/hostname'
import { known } from '../lib/known'
import { fetchApp, fetchAppTab, saveApp } from '../server/registry'

const TabBody = later(() => import('../components/apps/tab-views'), 'TabBody')

export const Route = createFileRoute('/apps/$name')({
  // The tab lives in the URL, not in component state: it survives a refresh,
  // it is linkable ("look at argus's settings"), and it renders on the
  // server, so the settings form is not a client-only surface.
  //
  // `range` is optional rather than defaulted here on purpose: an always-present
  // value would put `?range=7d` in every URL on the site, including the links
  // from the apps list that have nothing to do with the access tab.
  validateSearch: (search: Record<string, unknown>): AppSearch => {
    const tab = isAppTab(search.tab) ? search.tab : 'overview'
    return isAccessWindow(search.range) ? { tab, range: search.range } : { tab }
  },
  // The loader depends on the tab, so switching tabs refetches — that is what
  // lets the logs stay off the wire until the logs tab is actually open.
  loaderDeps: ({ search }) => ({ tab: search.tab, range: search.range ?? DEFAULT_WINDOW }),
  // The frame is awaited (it is a Postgres read, and a missing app has to be a
  // real 404 rather than a page that renders and then apologises). The tab's
  // own fan-out is NOT: it is returned as a promise and streamed in behind a
  // skeleton, so opening `access` — a Loki scan that takes up to a second —
  // puts the hero, the tab bar and the app's identity on screen immediately
  // and fills the body in when it arrives.
  loader: async ({ params, deps }) => {
    // fetchApp refuses a name that could not be an app's (lib/hostname
    // isAppName). Nothing links here with one, so a URL that carries one was
    // typed, and a typed URL deserves the not-found page below rather than an
    // error boundary over a rejected request.
    if (!isAppName(params.name)) throw notFound()
    // The identity, from this browser's memory past the first visit
    // (lib/known.ts): the tab bar and the hero must not wait a round trip
    // on every tab. The request rate and its spark move on every read and
    // are left out of the comparison; a change of state is not.
    const shell = await known(
      `app/${params.name}`,
      () => fetchApp({ data: { name: params.name } }),
      (s) =>
        JSON.stringify(
          s === null
            ? null
            : {
                ...s,
                status:
                  s.status === null
                    ? null
                    : {
                        state: s.status.state,
                        up: s.status.containerUp,
                        healthy: s.status.healthy,
                      },
              },
        ),
    )
    if (!shell) throw notFound()
    return {
      ...shell,
      tabData:
        deps.tab === 'health'
          ? null
          : fetchAppTab({
              data: { name: params.name, tab: deps.tab, accessWindow: deps.range },
            }),
    }
  },
  component: AppDetail,
  notFoundComponent: () => (
    <PlaceHead page="apps:apps" sub="Not found">
      No app by that name is in the registry.
    </PlaceHead>
  ),
})

type AppSearch = { tab: AppTab; range?: AccessWindow }

function AppDetail() {
  const loaded = Route.useLoaderData()
  const { app, setup, tabData } = loaded
  const { tab, range } = Route.useSearch()

  const at: At = {
    kind: 'app',
    name: app.name,
    tab,
    icon: app.hasIcon,
    postgres: app.postgres,
    vpn: app.egressContainer !== null,
  }
  const readOnly = app.managedInNix

  // What un-errors a failed tab body: anything that makes the loader hand
  // over a fresh tabData promise. The range is part of it so widening the
  // access window is itself a retry.
  const sectionKey = `${tab}:${range ?? ''}`

  // Edits go straight to Postgres — the database IS the working copy, and the
  // drift banner is what marks it as not-yet-applied. There is no separate
  // client-side draft to lose on a refresh. A refused edit (a validation
  // error, a lost session) shows above the sections rather than vanishing.
  const save = useAction()
  const patch = (p: AppPatch) => {
    save.run(() => saveApp({ data: { name: app.name, patch: p } }))
  }

  const notices = (
    <>
      {save.error !== null && (
        <Alert variant="destructive" className="mb-5">
          <AlertTitle>The change was not saved</AlertTitle>
          <AlertDescription>{save.error}</AlertDescription>
        </Alert>
      )}
      {readOnly && tab === 'settings' && (
        <Alert className="mb-5 text-subdued">
          <AlertDescription>
            This is what you are looking at now, so it is not changed here: a wrong setting would
            take away the page to undo it. It is written in{' '}
            <code>stacks/daedalus/daedalus.nix</code>.
          </AlertDescription>
        </Alert>
      )}
      {/* A new app on its way to its first container (lib/apps/setup.ts). */}
      {!readOnly && setup !== null && <SetupLine name={app.name} setup={setup} />}
    </>
  )
  const body =
    tab === 'health' || tabData === null ? (
      <AppHealth app={app} />
    ) : (
      <TabBody
        tab={tab}
        tabData={tabData}
        resetKey={sectionKey}
        ctx={{ frame: loaded, range: range ?? DEFAULT_WINDOW, patch }}
      />
    )

  if (tab === 'overview')
    return (
      <AppHero at={at} frame={loaded}>
        <Inside at={at} />
        {notices}
        <Together key={`${app.name}:${sectionKey}`}>{body}</Together>
      </AppHero>
    )
  return (
    <>
      <ThingHead
        at={at}
        {...(tab === 'deployments' && app.sourceMode !== 'local'
          ? {
              aside: (
                <BuildNowButton
                  app={app.name}
                  {...(app.buildOnBox
                    ? {}
                    : { disabled: true, reason: 'This server does not build it.' })}
                />
              ),
            }
          : {})}
      />
      {notices}
      <Together key={`${app.name}:${sectionKey}`}>{body}</Together>
    </>
  )
}
