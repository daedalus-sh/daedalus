import { asValidator, is, withMessage } from '../lib/contract/decode'
import { adminFn, readFn } from './fn'

// Settings › Network, Inbound and Outbound (wave 6.6.5).
//
// The effective record (each web app's reach and sign-in, each VPN exit and
// its tenants, each direct client's approved forward proxies) and the source
// that won each choice come from the host's export, which only the controller
// reads (agent/src/service/web/connectivity.rs). Node answers null, and the
// two sections stay hidden, until `network.effective` runs in Rust.

export type Reach = 'home' | 'public'
export type SignIn = 'box' | 'own' | 'none'

export type InboundRoute = {
  hostname: string
  reach: Reach
  signIn: SignIn
  /** `module`: its own default. `site`: site.json's legacy switch. `network`: network.json. */
  reachSource: string
  signInSource: string
  allows: { ownLogin: boolean; boxLogin: boolean; allowPublic: boolean }
}

export type Exit = {
  /** The vault entry that holds its config: a name, never the contents. */
  vault: string | null
  keyExpiry: string | null
  tenants: string[]
}

export type ExitRun = {
  app: string | null
  exit: string
  /** The exits this run may move to; one means it is pinned. */
  eligible: string[]
  source: string
  /** Per exit: what else restarts when this run moves there. */
  restartByExit: Record<string, string[]>
}

export type ForwardProxy = { allowed: string[]; selected: string | null }

export type NetworkEffective = {
  inbound: Record<string, InboundRoute>
  exits: Record<string, Exit>
  runs: Record<string, ExitRun>
  proxies: Record<string, ForwardProxy>
}

export const fetchNetworkEffective = readFn.handler(
  async (): Promise<NetworkEffective | null> => null,
)

// The screen's writes (wave 6.6.5): each edit goes into the site draft and
// reaches site/network.json with the next Apply (core/site/network-edit.ts).
// Node writes the draft today, as it writes every site edit; the screen that
// calls these appears only once `network.effective` runs in Rust.

export type { NetworkDraft, NetworkEdit } from '../core/site/network-edit'

const isText = (v: unknown): v is string => typeof v === 'string' && v.length > 0 && v.length <= 200
const isTextOrNull = (v: unknown): v is string | null => v === null || isText(v)

function isNetworkEdit(v: unknown): v is import('../core/site/network-edit').NetworkEdit {
  if (typeof v !== 'object' || v === null || Array.isArray(v)) return false
  const e = v as Record<string, unknown>
  const keys = Object.keys(e).sort().join(',')
  switch (e.kind) {
    case 'run':
    case 'app':
      return keys === 'exit,id,kind' && isText(e.id) && isTextOrNull(e.exit)
    case 'proxy':
      return keys === 'id,kind,peer' && isText(e.id) && isTextOrNull(e.peer)
    case 'addExit':
      return (
        keys === 'keyExpiry,kind,name,reminderDates,vault' &&
        isText(e.name) &&
        isText(e.vault) &&
        isText(e.keyExpiry) &&
        Array.isArray(e.reminderDates) &&
        e.reminderDates.length <= 12 &&
        e.reminderDates.every(isText)
      )
    case 'removeExit':
      return keys === 'kind,name' && isText(e.name)
    default:
      return false
  }
}

/** The draft's network edits against the committed file. */
export const fetchNetworkDraft = readFn.handler(async ({ context }) => {
  const { networkDraft } = await import('../core/site/network-edit')
  return networkDraft(await context.ctx())
})

/** One edit into the draft: a run's or an app's exit, a proxy, an exit added or removed. */
export const saveNetworkEditFn = adminFn
  .validator(
    asValidator(
      withMessage(
        is(isNetworkEdit, 'a network edit'),
        'expected { kind: run|app|proxy|addExit|removeExit, … }',
      ),
    ),
  )
  .handler(async ({ data, context }) => {
    const { saveNetworkEdit } = await import('../core/site/network-edit')
    return saveNetworkEdit(await context.ctx(), data)
  })
