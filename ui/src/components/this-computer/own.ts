import { useSyncExternalStore } from 'react'
import { client } from '../../lib/client'
import type { ThisComputer } from '../../lib/client/computer'
import type { ThisPhone } from '../../lib/client/phone'
import { canSignIn, isJoined } from './words'

// Who the app runs on, as its own service says: the bar and the devices list know it by this, with
// the server or without it.

export type Own = {
  /** Its id at the server, null before it has one. */
  id: string | null
  name: string
  os: string
  /** It belongs to a server, or this app does: it has a frame to stand in. */
  joined: boolean
  /** The server let this app in, so its pages can be asked for. */
  letIn: boolean
  /** This app can ask for that in the browser, with one press. */
  canSignIn: boolean
}

let own: Own | null = null
const heard = new Set<() => void>()

function tell(next: Own): Own {
  if (JSON.stringify(next) !== JSON.stringify(own)) {
    own = next
    for (const f of heard) f()
  }
  return next
}

/** A Mac's name on the network is its own one, spelled for a machine. */
const called = (hostname: string, os: string) =>
  os === 'macos' ? hostname.replace(/\.(local|lan|home)$/i, '').replaceAll('-', ' ') : hostname

export function tellComputer(c: ThisComputer): Own {
  const s = c.dashboard?.status
  return tell({
    id: s?.settings.node ?? own?.id ?? null,
    name: (s && called(s.hostname, c.platform)) ?? own?.name ?? 'This computer',
    os: c.platform,
    // A service that does not answer says nothing of whom it belongs to.
    joined: c.dashboard === null ? (own?.joined ?? true) : isJoined(c) || c.device !== null,
    letIn: c.device !== null,
    canSignIn: canSignIn(c),
  })
}

export const tellPhone = (p: ThisPhone): Own =>
  tell({
    id: p.node,
    name: p.name,
    os: p.os.startsWith('iPad') ? 'ipados' : 'ios',
    joined: true,
    letIn: true,
    canSignIn: false,
  })

/** Ask it once. Null in a browser. */
export async function readOwn(): Promise<Own | null> {
  // No log lines: only the page itself keeps those.
  const none = Number.MAX_SAFE_INTEGER
  if (client.computer !== null)
    return tellComputer(await client.computer.read({ service: none, own: none }))
  if (client.phone !== null) return tellPhone(await client.phone.read())
  return null
}

export const ownNow = (): Own | null => own

/** The app of a computer whose server did not let it in: this device's page is all there is. */
export const isAlone = (o: Own | null): boolean => client.computer !== null && o?.letIn === false

export const useOwn = (): Own | null =>
  useSyncExternalStore(
    (f) => {
      heard.add(f)
      return () => heard.delete(f)
    },
    () => own,
  )
