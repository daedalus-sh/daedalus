import { RouterProvider } from '@tanstack/react-router'
import { createRoot } from 'react-dom/client'
import { bootstrap, ControllerError } from './client'
import { getRouter } from './router'

async function start() {
  try {
    if (localStorage.getItem('daedalus:nav') === 'collapsed')
      document.documentElement.dataset.nav = 'collapsed'
  } catch {
    /* Storage may be disabled. */
  }
  await bootstrap()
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
  const link = document.createElement('a')
  const login = failure.code === 'sign-in' && location.pathname !== '/login'
  link.href = login
    ? '/login?next=' + encodeURIComponent(location.pathname + location.search)
    : location.href
  link.textContent = login ? 'Sign in' : 'Reload'
  document.querySelector('main')?.replaceChildren(failure.message + ' ', link)
})
