import { encode } from 'uqr'
import { get, type Refused } from './browser-sign-in'
import { isRecord } from './is-record'

// The paired devices, phones and computers' apps, as the controller lists them to an owner (agent/src/service/web/
// access/phones.rs): the ones that joined, and this session's own code with
// the phone that used it. Times are Unix seconds.

export type Level = 'look' | 'act'
export const LEVEL_OPTIONS: { value: Level; label: string }[] = [
  { value: 'look', label: 'Can look' },
  { value: 'act', label: 'Can look and act' },
]

export type Phone = {
  id: string
  /** Its machine id: the row and the page it has once it has reported. */
  node: string
  username: string
  name: string
  /** Null for a grant made with no level: it may do nothing. */
  level: Level | null
  seenAt: number | null
  addedAt: number | null
  /** Revoked, its tunnel not yet confirmed gone. */
  leaving: boolean
}

export type Joining = {
  id: string
  username: string | null
  level: Level
  expiresAt: number
  state: 'open' | 'waiting' | 'approved' | 'joined' | 'declined'
  /** The phone that used the code; null while nobody has. */
  phone: { key: string; name: string; digits: string } | null
}

/** `tunnels`: a device can get a way in from any network. */
export type Phones = { tunnels: boolean; phones: Phone[]; joining: Joining | null }

const STATES: readonly string[] = ['open', 'waiting', 'approved', 'joined', 'declined']
const levelOf = (v: unknown): Level | null => (v === 'look' || v === 'act' ? v : null)
const num = (v: unknown): number | null => (typeof v === 'number' ? v : null)

function phoneOf(v: unknown): Phone[] {
  if (!isRecord(v) || typeof v.id !== 'string' || typeof v.node !== 'string') return []
  if (typeof v.username !== 'string' || typeof v.name !== 'string') return []
  return [
    {
      id: v.id,
      node: v.node,
      username: v.username,
      name: v.name,
      level: levelOf(v.level),
      seenAt: num(v.seenAt),
      addedAt: num(v.addedAt),
      leaving: v.leaving === true,
    },
  ]
}

function joiningOf(v: unknown): Joining | null {
  if (!isRecord(v) || typeof v.id !== 'string' || typeof v.expiresAt !== 'number') return null
  const level = levelOf(v.level)
  if (level === null || typeof v.state !== 'string' || !STATES.includes(v.state)) return null
  const p = v.phone
  return {
    id: v.id,
    username: typeof v.username === 'string' ? v.username : null,
    level,
    expiresAt: v.expiresAt,
    state: v.state as Joining['state'],
    phone:
      isRecord(p) &&
      typeof p.key === 'string' &&
      typeof p.name === 'string' &&
      typeof p.digits === 'string'
        ? { key: p.key, name: p.name, digits: p.digits }
        : null,
  }
}

export function readPhones(v: unknown): Phones | null {
  if (!isRecord(v) || !Array.isArray(v.phones)) return null
  return {
    tunnels: v.tunnels === true,
    phones: v.phones.flatMap(phoneOf),
    joining: joiningOf(v.joining),
  }
}

export async function phones(): Promise<Phones | Refused> {
  const v = await get('phones')
  return (
    readPhones(v) ??
    (isRecord(v) && v.ok === false
      ? (v as Refused)
      : {
          ok: false,
          error: 'unknown',
          reason: 'The controller gave an answer this page cannot read.',
        })
  )
}

/** The code's dark squares as one SVG path, its quiet zone included in `size`. */
export function qrPath(text: string): { size: number; d: string } {
  const { size, data } = encode(text, { ecc: 'M', border: 4 })
  const d = data
    .flatMap((row, y) => row.map((dark, x) => (dark ? `M${String(x)} ${String(y)}h1v1h-1z` : '')))
    .join('')
  return { size, d }
}
