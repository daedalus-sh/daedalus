import { legacySignInOff } from '../core/controller-person'
import { reportEnvOnce } from './env'
import { countCall } from './legacy-calls'
import { enrollmentOwner } from './legacy-enrollment'

// The process's own work, the part no request asks for: the environment's
// startup report, the minute's expired pairing cleanup and the break-glass
// login's setup token. The build scheduler and the workspace icon export are
// the controller's since 6.8.6; the gateway sync, the runners' dispatcher and
// the controller link's minute since 6.3.6.
//
// `start()` runs once per process, when it is ready to serve: from server.mjs
// once the listener is up (through src/server.ts, the bundle's entry), and in
// dev from vite.config.ts's `daedalus:background` plugin, through the SSR
// environment's runner — the module graph requests use. `stop()` runs at
// shutdown. Both are idempotent; the started flag sits on globalThis because
// Vite re-evaluates this file on a save while the process lives on.

/** The pairing sweep's cadence. Since 6.3.6 the controller keeps its own link facts (machines_owner/tail.rs). */
export const CONTROLLER_LINK_EVERY_MS = 60_000

const SLOT = Symbol.for('daedalus.background')
type Slot = { link: ReturnType<typeof setInterval> | null }
const holder = globalThis as unknown as Record<symbol, Slot | undefined>

// Keep cleanup independent of page traffic. Concurrent Add and maintenance
// share a sweep by store, and a failed attempt waits for the next minute.
// Armed only while Node owns enrollment: under `rust` the controller sweeps
// its own expired tickets, tokens and peers (agent/src/controller/enrollment/
// cleanup.rs), and this sweep would find its store paused (wave 6.10.1).
function sweepExpired(): void {
  countCall('job', 'pair-sweep')
  void Promise.all([import('./pair'), import('../lib/repo/pair'), import('./wg-easy')])
    .then(([pair, repo, wg]) => pair.sweepTickets({ store: repo.pairStore, wg: wg.wgEasy() }))
    .catch(() => console.warn('pair: maintenance unavailable'))
}

/**
 * Start the background work. A required environment variable that is missing
 * throws here, before anything starts: the process should not serve on it.
 */
export function start(): void {
  if (holder[SLOT] !== undefined) return
  reportEnvOnce()
  const link =
    enrollmentOwner() === 'legacy' ? setInterval(sweepExpired, CONTROLLER_LINK_EVERY_MS) : null
  link?.unref()
  holder[SLOT] = { link }
  // The break-glass login's setup token, minted and printed only while
  // site.json turns the login on and no admin exists. With the legacy panel
  // sign-in off (6.4.5, PANEL_SIGNIN=controller) that login is shut, so the
  // job is not run at all: no count, no read of the admins. The controller's
  // recovery key and console code (6.4.4) are the way in then.
  if (legacySignInOff()) return
  countCall('job', 'setup-token')
  void import('../core/local-login').then((m) => m.announceSetupTokenOnce()).catch(() => {})
}

/** Stop every timer `start()` armed. Work already running finishes on its own. */
export function stop(): void {
  const slot = holder[SLOT]
  if (slot === undefined) return
  delete holder[SLOT]
  if (slot.link !== null) clearInterval(slot.link)
}
