import { readFileSync, renameSync, writeFileSync } from 'node:fs'
import { env } from './env'

// What still reaches this app, counted at the receiving end (wave 6.10.1).
// The pass-through in the agent goes only after a full day, across a nightly
// reboot, in which nothing reached Node; the agent counts what it passes
// (agent/src/service/legacy_calls.rs) and this counts what arrives, whoever
// sent it: both listeners (the TCP port a direct caller dials and the
// controller's socket), this process's own jobs, and its database queries.
//
// One ledger file, LEGACY_CALLS_FILE, on a snapshotted dataset beside the
// agent's, in the agent's format: totals and hour buckets by
// "<kind> <class>", the windows this process was counting (a heartbeat every
// 30 s, `clean` at a graceful stop) and the gaps it knows of (a stop that was
// not clean, an unreadable ledger). The controller exports both ledgers on its
// metrics page; a time a window does not cover while the container ran is a
// gap as well. Route names and catalog ids only: never a header, a query, a
// body or a parameter.
//
// Kinds: `recv` (a request, class `<listener>:<route>`), `job` (one cycle of
// the process's own work, host/background.ts and the timers it starts) and
// `db` (a query, by its first word: read, write, tx or other).

export const FORMAT = 1
const HEARTBEAT_S = 30
const FLUSH_MS = 2_000
const KEEP_HOURS = 8 * 24
const KEEP_ENTRIES = 400
const MAX_KEYS = 1024

export type Window = { boot: string; start: number; last: number; clean: boolean }
export type Gap = { from: number; to: number; why: string }
export type Ledger = {
  format: number
  end: string
  since: number
  windows: Window[]
  gaps: Gap[]
  totals: Record<string, number>
  hours: Record<string, Record<string, number>>
}
export type Kind = 'recv' | 'job' | 'db'

const nowS = () => Math.floor(Date.now() / 1000)
const hourOf = (t: number) => t - (t % 3600)

/** A class as a label: route names and catalog ids only. */
export function cleanClass(c: string): string {
  return /^[a-z0-9._:/-]{1,96}$/.test(c) ? c : 'other'
}

/**
 * The route name of a path: the audit's fifteen routes, as the agent names them.
 * The refused frame route has no name here: the agent answers it 404 and this app
 * has no such route (old-readers.test.ts), so a hit that reached it counts as other.
 */
export function classify(pathname: string): string {
  const p = pathname.replace(/^\/+/, '').split('/')
  const [a, b, c] = p
  if (a === 'api') {
    if (b === 'healthz' && p.length === 2) return 'healthz'
    if (b === 'auth') return 'auth'
    if (b === 'github' && c === 'webhook' && p.length === 3) return 'github-webhook'
    if (b === 'agent' && c === 'enroll') return 'agent-enroll'
    if (b === 'device' && c === 'pair') return 'device-pair'
    if (b === 'node' && c === 'pair' && p.length === 3) return 'node-pair'
    if (b === 'v1') return 'v1'
    if (b === 'app-icon') return 'app-icon'
    if (b === 'profile-picture' && p.length === 2) return 'profile-picture'
    if (b === 'shot-run') return 'shot-run'
    if (b === 'deploy-shot') return 'deploy-shot'
    if (b === 'controller') return c ? `controller:${cleanClass(c)}` : 'controller'
    return 'other'
  }
  if (a === 'settings' && b === 'github' && c === 'callback' && p.length === 3) {
    return 'github-callback'
  }
  if (a === 'mcp') {
    if (p.length === 1) return 'mcp'
    if (p.length === 2 && b === 'league') return 'mcp-league'
    if (p.length === 2 && b === 'aoe') return 'mcp-aoe'
    return 'other'
  }
  if (a === '_serverFn') return 'server-fn'
  return 'page'
}

/** A query's kind, by its first word. */
export function queryKind(text: string): 'read' | 'write' | 'tx' | 'other' {
  const word = /^\s*([a-z]+)/i.exec(text)?.[1]?.toLowerCase()
  if (word === 'select' || word === 'with' || word === 'show') return 'read'
  if (word === 'insert' || word === 'update' || word === 'delete' || word === 'merge') {
    return 'write'
  }
  if (word === 'begin' || word === 'commit' || word === 'rollback' || word === 'savepoint') {
    return 'tx'
  }
  return 'other'
}

function fresh(end: string, now: number): Ledger {
  return { format: FORMAT, end, since: now, windows: [], gaps: [], totals: {}, hours: {} }
}

/** A gap, merged into the newest one of the same reason when it continues it. */
export function addGap(l: Ledger, from: number, to: number, why: string): void {
  const last = l.gaps.at(-1)
  if (last !== undefined && last.why === why && from <= last.to + 2 * HEARTBEAT_S) {
    last.to = Math.max(last.to, to)
    return
  }
  l.gaps.push({ from, to, why })
}

function prune(l: Ledger, now: number): void {
  const oldest = hourOf(now) - KEEP_HOURS * 3600
  for (const h of Object.keys(l.hours)) if (Number(h) < oldest) delete l.hours[h]
  if (l.windows.length > KEEP_ENTRIES) l.windows.splice(0, l.windows.length - KEEP_ENTRIES)
  if (l.gaps.length > KEEP_ENTRIES) l.gaps.splice(0, l.gaps.length - KEEP_ENTRIES)
}

/** The ledger a process counts into: the previous one carried on, a window opened. */
export function openLedger(
  previous: Ledger | null | Error,
  end: string,
  boot: string,
  now: number,
): Ledger {
  let l: Ledger
  if (previous instanceof Error) {
    l = fresh(end, now)
    addGap(l, 0, now, `previous ledger unreadable: ${previous.message.slice(0, 120)}`)
  } else if (previous === null) {
    l = fresh(end, now)
  } else if (previous.format !== FORMAT || previous.end !== end) {
    l = fresh(end, now)
    addGap(l, 0, now, 'ledger of another format or end')
  } else {
    l = previous
  }
  const w = l.windows.at(-1)
  if (w !== undefined && !w.clean) {
    const to = Math.max(w.last, Math.min(w.last + HEARTBEAT_S, now))
    addGap(l, w.last, to, 'stopped without a clean stop: counts after the last write may be lost')
  }
  l.windows.push({ boot, start: now, last: now, clean: false })
  prune(l, now)
  return l
}

/** One call; returns its running total. */
export function countInto(l: Ledger, kind: Kind, cls: string, now: number): number {
  let key = `${kind} ${cleanClass(cls)}`
  if (!(key in l.totals) && Object.keys(l.totals).length >= MAX_KEYS) key = `${kind} other`
  const hour = String(hourOf(now))
  const bucket = l.hours[hour] ?? {}
  l.hours[hour] = bucket
  bucket[key] = (bucket[key] ?? 0) + 1
  const total = (l.totals[key] ?? 0) + 1
  l.totals[key] = total
  return total
}

/** The heartbeat: the window reaches `now`. */
export function beat(l: Ledger, now: number): void {
  const w = l.windows.at(-1)
  if (w !== undefined) w.last = Math.max(w.last, now)
  prune(l, now)
}

// ── the process's ledger ──────────────────────────────────────────────────

type Live = { ledger: Ledger; path: string; dirty: boolean; timer: ReturnType<typeof setInterval> }
const SLOT = Symbol.for('daedalus.legacyCalls')
const holder = globalThis as unknown as Record<symbol, Live | undefined>

function read(path: string): Ledger | null | Error {
  try {
    return JSON.parse(readFileSync(path, 'utf8')) as Ledger
  } catch (e) {
    if ((e as NodeJS.ErrnoException).code === 'ENOENT') return null
    return e instanceof Error ? e : new Error(String(e))
  }
}

function write(path: string, l: Ledger): void {
  const tmp = `${path}.tmp`
  writeFileSync(tmp, JSON.stringify(l))
  renameSync(tmp, path)
}

function bootId(): string {
  try {
    return readFileSync('/proc/sys/kernel/random/boot_id', 'utf8').trim()
  } catch {
    return ''
  }
}

/**
 * Start counting into LEGACY_CALLS_FILE. Without it nothing is counted, and
 * the agent sees this end's missing heartbeat as a gap. Idempotent.
 */
export function startLegacyCalls(): void {
  if (holder[SLOT] !== undefined) return
  const path = env.get('LEGACY_CALLS_FILE')
  if (path === undefined) {
    console.warn('[legacy-calls] not counted: LEGACY_CALLS_FILE is unset')
    return
  }
  const now = nowS()
  const ledger = openLedger(read(path), 'node', bootId(), now)
  try {
    write(path, ledger)
  } catch {
    console.error('[legacy-calls] ledger unwritable: not counted')
    return
  }
  let lastBeat = now
  let lastFlush = 0
  const timer = setInterval(() => {
    const live = holder[SLOT]
    if (live === undefined) return
    const t = nowS()
    if (t >= lastBeat + HEARTBEAT_S) {
      lastBeat = t
      beat(live.ledger, t)
      live.dirty = true
    }
    if (live.dirty && Date.now() >= lastFlush + FLUSH_MS) {
      try {
        write(live.path, live.ledger)
        live.dirty = false
        lastFlush = Date.now()
      } catch {
        console.warn('[legacy-calls] ledger not written')
      }
    }
  }, 1_000)
  timer.unref()
  holder[SLOT] = { ledger, path, dirty: false, timer }
  console.log(`[legacy-calls] counting since ${ledger.since}`)
}

/** A graceful stop: the window marked clean and written. Idempotent. */
export function stopLegacyCalls(): void {
  const live = holder[SLOT]
  if (live === undefined) return
  delete holder[SLOT]
  clearInterval(live.timer)
  beat(live.ledger, nowS())
  const w = live.ledger.windows.at(-1)
  if (w !== undefined) w.clean = true
  try {
    write(live.path, live.ledger)
  } catch {
    console.warn('[legacy-calls] the clean stop was not written')
  }
}

/** One call of `kind`. A no-op until counting started (tests, dev). */
export function countCall(kind: Kind, cls: string): void {
  const live = holder[SLOT]
  if (live === undefined) return
  countInto(live.ledger, kind, cls, nowS())
  live.dirty = true
}

/** One request on `listener`, by its route (or `static`, for a file server.mjs serves). */
export function countRequest(listener: 'tcp' | 'socket', request: Request, route?: 'static'): void {
  if (holder[SLOT] === undefined) return
  let name: string = route ?? 'other'
  if (route === undefined) {
    try {
      name = classify(new URL(request.url).pathname)
    } catch {
      // An unparsable URL names no route.
    }
  }
  countCall('recv', `${listener}:${name}`)
}

/** One database query, by its first word. */
export function countQuery(text: string): void {
  if (holder[SLOT] === undefined) return
  countCall('db', queryKind(text))
}
