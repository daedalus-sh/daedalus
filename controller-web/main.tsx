import { RouterProvider } from '@tanstack/react-router'
import { createRoot } from 'react-dom/client'
import { Start } from './components/start'
import { ThisComputerPage } from './components/this-computer'
import { THIS_COMPUTER } from './components/this-computer/frame'
import { ThisPhonePage } from './components/this-computer/phone'
import { isAccessPage } from './lib/browser-sign-in'
import { client } from './lib/client'
import { keepLooking, openKept } from './lib/operation'
import { getRouter } from './router'

/** What the app runs on, which needs no server; null in a browser. */
function own() {
  if (client.computer !== null) return <ThisComputerPage computer={client.computer} />
  if (client.phone !== null) return <ThisPhonePage phone={client.phone} />
  return null
}

function page() {
  const here = location.pathname
  // Signing in is with the controller itself, before anyone may ask anything.
  if (isAccessPage(here)) return <RouterProvider router={getRouter()} />
  const device = here === THIS_COMPUTER ? own() : null
  // A computer's own page asks for itself: it may belong to no server yet.
  if (device === null || client.phone !== null) {
    void openKept()
    keepLooking()
  }
  return device ?? <Start />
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
