import '../app.css'
import { createRootRoute, HeadContent, Outlet } from '@tanstack/react-router'
import { useLayoutEffect } from 'react'
import { ErrorPanel, NotFoundPanel } from '../components/error'
import { RouteProgress } from '../components/shell/route-progress'
import { Shell } from '../components/shell/shell'
import { isAccessPage } from '../lib/browser-sign-in'
import { known } from '../lib/known'
import { drawnBy } from '../lib/modules/drawn'
import { composeModules } from '../lib/modules/faces'
import { MODULES } from '../lib/modules/registry'
import { useResolvedScheme } from '../lib/scheme'
import { UNBOUND_SITE } from '../lib/site'
import { SiteProvider } from '../lib/site-context'
import { DEFAULT_THEME, presetById, themeCss } from '../lib/theme'
import { fetchModuleTabs } from '../server/modules'
import { fetchAccount } from '../server/profile'
import { fetchLoginShell, fetchShell } from '../server/shell'

// Which pages are offered, in what order and fronted by which modules is
// `modules.tabs`, the modules' manifests as the controller resolves them;
// how each looks is the shell's copy of the trusted views, or the name a
// page its module draws declares.
export const Route = createRootRoute({
  loader: async ({ location }) => {
    if (isAccessPage(location.pathname))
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
    const [shell, tabs] = await Promise.all([
      known('shell', fetchShell),
      known('tabs', fetchModuleTabs),
    ])
    const { modules, missing } = composeModules(
      tabs,
      MODULES,
      shell.modules,
      (category, tab) => drawnBy(category, tab).length > 0,
    )
    return { ...shell, modules, missing, account: fetchAccount() }
  },
  component: Frame,
  errorComponent: ErrorPanel,
  notFoundComponent: NotFoundPanel,
})
function Frame() {
  const children = <Outlet />
  const { theme, site, modules, account, engineOverride } = Route.useLoaderData()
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
