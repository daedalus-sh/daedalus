import { RouterProvider } from '@tanstack/react-router'
import { createRoot } from 'react-dom/client'
import { THIS_COMPUTER, ThisComputerPage } from './components/this-computer'
import { isAccessPage } from './lib/browser-sign-in'
import { client } from './lib/client'
import { bootstrap, ControllerError } from './lib/operation'
import { getRouter } from './router'

const target = () => {
  const el = document.getElementById('controller')
  if (!el) throw new ControllerError('invalid')
  return el
}

/** An app with no box to show shows its own computer, and comes back here. */
function thisComputer() {
  const back = encodeURIComponent(location.pathname + location.search)
  location.replace(`${THIS_COMPUTER}?back=${back}`)
}

const LOOK_MS = 5_000
/** Longer than a controller takes to restart. */
const GONE_AFTER = 6

/** The box may leave while its screens are open. */
function watch() {
  let missed = 0
  const look = async () => {
    missed = (await client.reachable()) ? 0 : missed + 1
    if (missed >= GONE_AFTER) thisComputer()
    else setTimeout(look, LOOK_MS)
  }
  setTimeout(look, LOOK_MS)
}

async function start() {
  try {
    if (localStorage.getItem('daedalus:nav') === 'collapsed')
      document.documentElement.dataset.nav = 'collapsed'
  } catch {
    /* Storage may be disabled. */
  }
  if (client.computer !== null) {
    if (location.pathname === THIS_COMPUTER) {
      createRoot(target()).render(<ThisComputerPage computer={client.computer} />)
      return
    }
    try {
      await bootstrap()
    } catch (e) {
      const known = e instanceof ControllerError && !['sign-in', 'unavailable'].includes(e.code)
      if (known) throw e
      thisComputer()
      return
    }
    watch()
  } else if (!isAccessPage(location.pathname)) {
    // These pages authenticate directly with the controller.
    await bootstrap()
  }
  const router = getRouter()
  await router.load()
  const root = router.state.matches[0]
  if (!root?.loaderData) throw root?.error ?? new ControllerError('unavailable')
  createRoot(target()).render(<RouterProvider router={router} />)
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
