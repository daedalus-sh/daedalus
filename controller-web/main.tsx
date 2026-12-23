import { RouterProvider } from '@tanstack/react-router'
import { createRoot } from 'react-dom/client'
import { ThisComputerPage } from './components/this-computer'
import { THIS_COMPUTER } from './components/this-computer/frame'
import { ThisPhonePage } from './components/this-computer/phone'
import { isAccessPage } from './lib/browser-sign-in'
import { client } from './lib/client'
import { bootstrap, ControllerError } from './lib/operation'
import { getRouter } from './router'

const target = () => {
  const el = document.getElementById('controller')
  if (!el) throw new ControllerError('invalid')
  return el
}

/** A phone in the hand is not kept waiting: its own page asks on. Once: a slow
 * way to the box would otherwise send the person back and forth. */
const PHONE_MS = 4_000
const WAITED = 'daedalus:waited'
const patience = () =>
  client.phone !== null && sessionStorage.getItem(WAITED) === null ? PHONE_MS : undefined

/** An app with no box to show shows what it runs on, and comes back here. */
function thisComputer() {
  sessionStorage.setItem(WAITED, '1')
  const back = encodeURIComponent(location.pathname + location.search)
  location.replace(`${THIS_COMPUTER}?back=${back}`)
}

/** The page around the app's own computer or phone; null in a browser. */
function own() {
  if (client.computer !== null) return <ThisComputerPage computer={client.computer} />
  if (client.phone !== null) return <ThisPhonePage phone={client.phone} />
  return null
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
  client.phone?.fit()
  const page = own()
  if (page !== null) {
    if (location.pathname === THIS_COMPUTER) {
      createRoot(target()).render(page)
      return
    }
    try {
      await bootstrap(patience())
      sessionStorage.removeItem(WAITED)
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
