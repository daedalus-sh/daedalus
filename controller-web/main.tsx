import { RouterProvider } from '@tanstack/react-router'
import { createRoot } from 'react-dom/client'
import { isAccessPage } from './lib/browser-sign-in'
import { bootstrap, ControllerError } from './lib/operation'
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
  // Signed out: go straight to the controller's sign-in page (6.4.5 retired /login).
  if (failure.code === 'sign-in' && !location.pathname.startsWith('/access')) {
    location.replace('/access/sign-in')
    return
  }
  const link = document.createElement('a')
  link.href = location.href
  link.textContent = 'Reload'
  document.querySelector('main')?.replaceChildren(failure.message + ' ', link)
})
