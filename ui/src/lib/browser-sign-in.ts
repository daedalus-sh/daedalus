import { isRecord } from './is-record'

// The controller's own browser sign-in (wave 6.4.2), from the browser. Rust
// holds the people, the sessions and every check (agent/src/service/web/
// access.rs); these pages only draw them. The calls go straight to the
// controller's `/access/api/*`: the session cookie is HttpOnly, so nothing here
// could read it.

/** The pages, open to a visitor with no session and drawn in the bare frame. */
export const ACCESS_PAGES = [
  '/access',
  '/access/',
  '/access/sign-in',
  '/access/setup',
  '/access/recover',
] as const

export const isAccessPage = (pathname: string): boolean =>
  (ACCESS_PAGES as readonly string[]).includes(pathname)

export type Role = 'owner' | 'member' | 'guest'
export const ROLES: readonly Role[] = ['owner', 'member', 'guest']

export type Limits = { maxSeconds: number; idleSeconds: number }

export type Session =
  /** `reason` when the door is on and cannot answer now. */
  | { state: 'off'; reason?: string }
  /** `passkeys`: somebody signs in with one here. */
  | { state: 'signed-out'; ownerExists: boolean; passkeys: boolean; limits: Limits }
  | {
      state: 'signed-in'
      username: string
      role: Role
      /** Unix seconds: the session ends then, however busy. */
      expiresAt: number
      /** Unix seconds: the session ends then unless it is used again. */
      idleAt: number
      /** A computer's own home, whose pages are few. */
      ownHome: boolean
      limits: Limits
    }

/**
 * The Pocket ID account an owner linked to a person, by its id: what
 * Settings › You edits for them. Optional; null for none.
 */
export type PocketIdLink = { subject: string; linkedAt: number; linkedBy: string }

export type Person = {
  username: string
  role: Role
  disabled: boolean
  sessions: number
  pocketId: PocketIdLink | null
}

const linkOf = (v: unknown): PocketIdLink | null =>
  isRecord(v) &&
  typeof v.subject === 'string' &&
  typeof v.linkedAt === 'number' &&
  typeof v.linkedBy === 'string'
    ? { subject: v.subject, linkedAt: v.linkedAt, linkedBy: v.linkedBy }
    : null

/** A refusal in the shape `useAction` shows (lib/result.ts). */
export type Refused = { ok: false; reason: string; error: string }

const API = '/access/api/'

const isRole = (v: unknown): v is Role => v === 'owner' || v === 'member' || v === 'guest'

const limitsOf = (v: unknown): Limits =>
  isRecord(v) && typeof v.maxSeconds === 'number' && typeof v.idleSeconds === 'number'
    ? { maxSeconds: v.maxSeconds, idleSeconds: v.idleSeconds }
    : { maxSeconds: 30 * 86_400, idleSeconds: 7 * 86_400 }

/** What `/access/api/session` (or a sign-in's answer) says, read defensively. */
export function readSession(v: unknown): Session {
  if (!isRecord(v) || typeof v.signedIn !== 'boolean') return { state: 'off' }
  const limits = limitsOf(v.limits)
  if (!v.signedIn)
    return {
      state: 'signed-out',
      ownerExists: v.ownerExists === true,
      passkeys: v.passkeys === true,
      limits,
    }
  if (
    typeof v.username !== 'string' ||
    !isRole(v.role) ||
    typeof v.expiresAt !== 'number' ||
    typeof v.idleAt !== 'number'
  ) {
    return { state: 'off' }
  }
  return {
    state: 'signed-in',
    username: v.username,
    role: v.role,
    expiresAt: v.expiresAt,
    idleAt: v.idleAt,
    ownHome: v.ownHome === true,
    limits,
  }
}

/** The controller's JSON, or null when what answered was not the door (it is off). */
async function json(res: Response): Promise<unknown> {
  if (res.type === 'opaqueredirect') return null
  if (!(res.headers.get('content-type') ?? '').startsWith('application/json')) return null
  return res.json().catch(() => null)
}

const SILENT: Refused = {
  ok: false,
  error: 'silent',
  reason: 'Your home did not answer. Try again.',
}

const refusal = (status: number, v: unknown): Refused =>
  isRecord(v) && typeof v.error === 'string' && typeof v.message === 'string'
    ? { ok: false, error: v.error, reason: v.message }
    : status >= 500
      ? SILENT
      : status === 404 || v === null
        ? {
            ok: false,
            error: 'off',
            reason: 'Signing in with a password is not switched on.',
          }
        : { ok: false, error: 'unknown', reason: 'Your home refused this.' }

/** Who this browser is to the controller. */
export async function session(): Promise<Session> {
  const res = await fetch(`${API}session`, {
    credentials: 'same-origin',
    redirect: 'manual',
    cache: 'no-store',
  })
  const v = await json(res)
  if (res.ok) return readSession(v)
  return isRecord(v) && typeof v.message === 'string'
    ? { state: 'off', reason: v.message }
    : { state: 'off' }
}

/** One POST to the door: its answer, or the refusal to show. */
export async function post(path: string, body: Record<string, string> = {}): Promise<unknown> {
  const res = await fetch(`${API}${path}`, {
    method: 'POST',
    credentials: 'same-origin',
    redirect: 'manual',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body),
  }).catch(() => null)
  if (res === null) return SILENT
  const v = await json(res)
  return res.ok && v !== null ? v : refusal(res.status, v)
}

/** One GET from the door: its answer, or the refusal to show. */
export async function get(path: string): Promise<unknown> {
  const res = await fetch(`${API}${path}`, {
    credentials: 'same-origin',
    redirect: 'manual',
    cache: 'no-store',
  }).catch(() => null)
  if (res === null) return SILENT
  const v = await json(res)
  return res.ok && v !== null ? v : refusal(res.status, v)
}

/** Everyone, for an owner; the refusal for anyone else. */
export async function people(): Promise<Person[] | Refused> {
  const v = await get('people')
  if (!isRecord(v) || !Array.isArray(v.people)) {
    return isRecord(v) && v.ok === false ? (v as Refused) : refusal(200, v)
  }
  return v.people.flatMap((p): Person[] =>
    isRecord(p) && typeof p.username === 'string' && isRole(p.role)
      ? [
          {
            username: p.username,
            role: p.role,
            disabled: p.disabled === true,
            sessions: typeof p.sessions === 'number' ? p.sessions : 0,
            pocketId: linkOf(p.pocketId),
          },
        ]
      : [],
  )
}

// ── recovery (wave 6.4.4) ────────────────────────────────────────────────
// The recovery key and the console code: the controller makes, keeps and
// checks both (agent/people/src/recovery.rs). A key arrives in exactly one
// answer, under `recoveryKey`; the pages show it once and keep it nowhere.

/** The key an answer carries (a rotation, a recovery), if any. */
export const recoveryKeyOf = (v: unknown): string | null =>
  isRecord(v) && typeof v.recoveryKey === 'string' && v.recoveryKey !== '' ? v.recoveryKey : null

/** Whether this box prints a console code on its own screen when asked. */
export async function consolePrints(): Promise<boolean> {
  const res = await fetch(`${API}recover`, {
    credentials: 'same-origin',
    redirect: 'manual',
    cache: 'no-store',
  })
  const v = await json(res)
  return res.ok && isRecord(v) && v.consolePrint === true
}

export type Recovery = {
  /** Unix seconds the owner's live key was made; null when they hold none. */
  keyMadeAt: number | null
  /** Unix seconds an outstanding console code stops working. */
  consoleUntil: number | null
  consolePrint: boolean
  /** The key as the computers know it; null from a home that takes none. */
  home: OneKey | null
}

/** Whose key the computers know, `of` whom, and how many computers joined. */
export type OneKey = { key: 'mine' | 'other' | 'none'; of: string | null; computers: number }

function oneKey(v: unknown): OneKey | null {
  if (!isRecord(v) || typeof v.computers !== 'number') return null
  const key = (['mine', 'other', 'none'] as const).find((k) => k === v.key)
  if (key === undefined) return null
  return { key, of: typeof v.of === 'string' ? v.of : null, computers: v.computers }
}

/** An owner's recovery as it stands; the refusal for anyone else. */
export async function recovery(): Promise<Recovery | Refused> {
  const res = await fetch(`${API}recovery`, {
    credentials: 'same-origin',
    redirect: 'manual',
    cache: 'no-store',
  })
  const v = await json(res)
  if (!res.ok || !isRecord(v)) return refusal(res.status, v)
  const at = (x: unknown) => (typeof x === 'number' ? x : null)
  return {
    keyMadeAt: at(v.keyMadeAt),
    consoleUntil: at(v.consoleUntil),
    consolePrint: v.consolePrint === true,
    home: oneKey(v.home),
  }
}

/** Where a person goes once in: the app's own pages open to an owner alone. */
export function homeOf(answer: unknown): string {
  const s = readSession(answer)
  return s.state === 'signed-in' && s.role === 'owner' ? '/' : '/access'
}
