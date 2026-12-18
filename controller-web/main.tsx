import { RouterProvider } from '@tanstack/react-router'
import { createRoot } from 'react-dom/client'
import { bootstrap, ControllerError } from './client'
import { isAccessPage } from './lib/browser-sign-in'
import { getRouter } from './router'

async function start() {
  try {
    if (localStorage.getItem('daedalus:nav') === 'collapsed')
      document.documentElement.dataset.nav = 'collapsed'
  } catch {
    /* Storage may be disabled. */
  }
  // These pages authenticate directly with the controller, even when Node is down.
  if (!isAccessPage(location.pathname)) await bootstrap()
  const router = getRouter()
  await router.load()
  const root = router.state.matches[0]
  if (!root?.loaderData) throw root?.error ?? new ControllerError('unavailable')
  const target = document.getElementById('controller')
  if (!target) throw new ControllerError('invalid')
  createRoot(target).render(<RouterProvider router={router} />)
}
start().catch((error) => {
  const failure = error instanceof ControllerError ? error : new ControllerError('unavailable')
  // Signed out: go straight to the sign-in page, which returns here after.
  if (failure.code === 'sign-in' && location.pathname !== '/login') {
    location.replace('/login?next=' + encodeURIComponent(location.pathname + location.search))
    return
  }
  const link = document.createElement('a')
  link.href = location.href
  link.textContent = 'Reload'
  document.querySelector('main')?.replaceChildren(failure.message + ' ', link)
})
