import '../app.css'
import { createRootRoute, HeadContent, Outlet, redirect, useRouter } from '@tanstack/react-router'
import { useEffect, useLayoutEffect } from 'react'
import { ErrorPanel, NotFoundPanel } from '../components/error'
import { RouteProgress } from '../components/shell/route-progress'
import { Shell } from '../components/shell/shell'
import { THIS_COMPUTER } from '../components/this-computer/frame'
import { ownNow } from '../components/this-computer/own'
import { isAccessPage } from '../lib/browser-sign-in'
import { client } from '../lib/client'
import { hasOwnPage } from '../lib/client/device'
import { insteadOf } from '../lib/gone'
import { nameHomeComputer } from '../lib/home-computer'
import { known } from '../lib/known'
import { drawnBy } from '../lib/modules/drawn'
import { composeModules } from '../lib/modules/faces'
import { MODULES } from '../lib/modules/registry'
import { beginsAtStart, isOwnHome } from '../lib/operation'
import { useResolvedScheme } from '../lib/scheme'
import { UNBOUND_SITE } from '../lib/site'
import { SiteProvider } from '../lib/site-context'
import { DEFAULT_THEME, presetById, themeCss } from '../lib/theme'
import { fetchModuleTabs } from '../server/modules'
import { fetchAccount } from '../server/profile'
import { fetchLoginShell, fetchShell } from '../server/shell'

/** An app's own page waits this long for the server's half of the frame. */
const FRAME_MS = 400

/** The frame with nothing of the server's in it. `filled`: whether that came after all. */
const bare = (filled: Promise<boolean>) => ({
  // As the computer or the phone is: the server's choice is not known.
  theme: { ...DEFAULT_THEME, scheme: 'system' as const },
  site: UNBOUND_SITE,
  modules: [],
  missing: [] as string[],
  engineOverride: false,
  account: Promise.resolve(null),
  bare: true,
  filled,
})

// Which pages are offered, in what order and fronted by which modules is
// `modules.tabs`, the modules' manifests as the controller resolves them;
// how each looks is the shell's copy of the trusted views, or the name a
// page its module draws declares.
export const Route = createRootRoute({
  // An app the server did not let in has its own page and no other.
  beforeLoad: ({ location }) => {
    const instead = insteadOf(location.pathname)
    if (instead !== undefined) throw redirect({ ...instead, replace: true })
    if (isOwnHome() && location.pathname !== '/start' && !isAccessPage(location.pathname))
      throw redirect({ to: '/start', replace: true })
    if (client.computer !== null && ownNow()?.letIn === false) {
      if (location.pathname !== THIS_COMPUTER) throw redirect({ to: THIS_COMPUTER })
      return
    }
    if (location.pathname === '/' && beginsAtStart() && client.phone === null)
      throw redirect({ to: '/start', replace: true })
  },
  loader: async ({ location }) => {
    if (isAccessPage(location.pathname) || isOwnHome())
      return {
        theme: { ...DEFAULT_THEME, scheme: 'system' as const },
        site: UNBOUND_SITE,
        modules: null,
        missing: [] as string[],
        engineOverride: false,
        account: null,
      }
    if (location.pathname === '/login')
      return {
        ...(await fetchLoginShell()),
        modules: null,
        missing: [] as string[],
        engineOverride: false,
        account: null,
      }
    const asked = Promise.all([known('shell', fetchShell), known('tabs', fetchModuleTabs)])
    const said =
      hasOwnPage && location.pathname === THIS_COMPUTER
        ? await Promise.race([
            asked.catch(() => null),
            new Promise<null>((done) => setTimeout(() => done(null), FRAME_MS)),
          ])
        : await asked
    if (said === null)
      return bare(
        asked.then(
          () => true,
          () => false,
        ),
      )
    const [shell, tabs] = said
    nameHomeComputer(shell.computer)
    const { modules, missing } = composeModules(
      tabs,
      MODULES,
      shell.modules,
      (category, tab) => drawnBy(category, tab).length > 0,
    )
    return { ...shell, modules, missing, account: fetchAccount() }
  },
  component: Frame,
  // Without the shell round it, so it stands in the middle by itself.
  errorComponent: (e) => (
    <main className="mx-auto max-w-[44rem] px-6 pt-[18vh]">
      <ErrorPanel {...e} />
    </main>
  ),
  notFoundComponent: NotFoundPanel,
})
function Frame() {
  const children = <Outlet />
  const data = Route.useLoaderData()
  const { theme, site, modules, account, engineOverride } = data
  const filled = 'filled' in data ? data.filled : null
  const router = useRouter()
  useEffect(() => {
    void filled?.then((yes) => (yes ? router.invalidate() : undefined))
  }, [filled, router])
  const scheme = useResolvedScheme(theme.scheme)
  useLayoutEffect(() => {
    document.documentElement.dataset.theme = scheme
    document.documentElement.dataset.themeSource = theme.scheme
  }, [scheme, theme.scheme])
  return (
    <>
      <style>{themeCss(presetById(theme.presetId))}</style>
      <HeadContent />
      <RouteProgress />
      <SiteProvider site={site}>
        {modules === null || account === null ? (
          children
        ) : (
          <Shell theme={theme} modules={modules} account={account} engineOverride={engineOverride}>
            {children}
          </Shell>
        )}
      </SiteProvider>
    </>
  )
}
