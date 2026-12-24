import { createRouter as createTanStackRouter } from '@tanstack/react-router'
import { ErrorPanel, NotFoundPanel } from './components/error'
import { client } from './lib/client'
import { linkNow, newPage, onLink } from './lib/client/link'
import { followMoves } from './lib/gone'
import { attachRouter } from './lib/known'
import { routeTree } from './routeTree.gen'

export function getRouter() {
  const router = createTanStackRouter({
    routeTree,
    scrollRestoration: true,
    // Preload on hover, and keep the preloaded result long enough for the
    // click to use it: a preload stale time of 0 marks it stale the instant
    // it lands, so the click fetches everything a second time.
    //
    // 15s of staleness is safe because a mutation reloads through
    // `router.invalidate()` (components/use-action.ts), which ignores it.
    defaultPreload: 'intent',
    defaultPreloadStaleTime: 15_000,
    // Same window for an ordinary navigation, so bouncing between two tabs
    // does not re-run a fan-out that cannot have changed yet.
    defaultStaleTime: 15_000,

    // A page that failed is one page: the frame around it stays.
    defaultErrorComponent: ErrorPanel,
    // And one that went away while it was open: the router's own is a bare line.
    defaultNotFoundComponent: NotFoundPanel,

    // No `defaultPendingComponent`: a pending component REPLACES the whole
    // route. The pages return their slow work as an unawaited promise and
    // render a skeleton shaped like the panel that is coming (components/
    // skeleton.tsx), so a loader is only "pending" for the small awaited part
    // — covered by the progress bar in __root, never worth blanking a page
    // that is already on screen.
  })
  // The loaders' memory (lib/known.ts) reloads through this router when a
  // remembered answer turns out to have changed, and reads fresh whenever
  // the app itself asks for a reload.
  attachRouter(router)
  followMoves(router.history)
  return router
}

type AppRouter = ReturnType<typeof getRouter>

/**
 * Keep the pages with the server: when it is back, everything on screen is read
 * again, in place. `returns` is the count from before they were first read.
 */
export function follow(router: AppRouter, returns: number): void {
  const again = () => {
    if (linkNow().returns === returns) return
    returns = linkNow().returns
    void router.invalidate()
  }
  onLink(again)
  again()
  // The page the app opened on was read before this: its age stands.
  router.subscribe('onBeforeNavigate', ({ hrefChanged, fromLocation }) => {
    if (hrefChanged && fromLocation !== undefined) newPage()
  })
  // VoiceOver goes on from the new page's title, not from the link that led there.
  if (client.phone !== null)
    router.subscribe('onResolved', ({ pathChanged, fromLocation }) => {
      if (!pathChanged || fromLocation === undefined) return
      const title = document.querySelector<HTMLElement>('main h1')
      if (title === null) return
      title.tabIndex = -1
      title.focus({ preventScroll: true })
    })
}

declare module '@tanstack/react-router' {
  interface Register {
    router: ReturnType<typeof getRouter>
  }
}
