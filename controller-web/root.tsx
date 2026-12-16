import '../app.css'
import { createRootRoute, HeadContent, Outlet } from '@tanstack/react-router'
import { useLayoutEffect } from 'react'
import { ErrorPanel, NotFoundPanel } from '../components/error'
import { RouteProgress } from '../components/shell/route-progress'
import { Shell } from '../components/shell/shell'
import { known } from '../lib/known'
import { useResolvedScheme } from '../lib/scheme'
import { SiteProvider } from '../lib/site-context'
import { presetById, themeCss } from '../lib/theme'
import { fetchAccount } from '../server/profile'
import { fetchLoginShell, fetchShell } from '../server/shell'

export const Route = createRootRoute({
  loader: async ({ location }) =>
    location.pathname === '/login'
      ? { ...(await fetchLoginShell()), modules: null, engineOverride: false, account: null }
      : { ...(await known('shell', fetchShell)), account: fetchAccount() },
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
