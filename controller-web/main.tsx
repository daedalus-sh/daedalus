import { RouterProvider } from '@tanstack/react-router'
import { createRoot } from 'react-dom/client'
import { Start } from './components/start'
import { isAccessPage } from './lib/browser-sign-in'
import { client } from './lib/client'
import { keepLooking, openKept } from './lib/operation'
import { watchProblems } from './lib/problems'
import { getRouter } from './router'

watchProblems()

function page() {
  // Signing in is with the controller itself, before anyone may ask anything.
  if (isAccessPage(location.pathname)) return <RouterProvider router={getRouter()} />
  void openKept()
  keepLooking()
  return <Start />
}

try {
  if (localStorage.getItem('daedalus:nav') === 'collapsed')
    document.documentElement.dataset.nav = 'collapsed'
} catch {
  /* Storage may be disabled. */
}
// A browser alone: an app has its pages with it.
if (client.computer === null && client.phone === null && 'serviceWorker' in navigator)
  navigator.serviceWorker.register('/sw.js').catch(() => {})
client.phone?.fit()
const target = document.getElementById('controller')
if (target) createRoot(target).render(page())
