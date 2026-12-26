import type { NavigateOptions } from '@tanstack/react-router'
import type {
  Concern,
  Happened,
  Owner,
  Verdict,
  Waiting,
  WaitingKind,
} from '../host/controller/generated'
import { called } from './called'
import { homeComputer } from './home-computer'
import type { ModuleManifest } from './modules/manifest'
import { allPages, type Page, type PlaceId, placeOf, servicesOf } from './places'

// What Home says of the controller's answers: the words of a row, and the page each leads to.

const page = (key: string, modules: readonly ModuleManifest[]): Page | undefined =>
  allPages(modules).find((p) => p.key === key)

const app = (name: string, tab = 'overview'): NavigateOptions =>
  ({ to: '/apps/$name', params: { name }, search: { tab } }) as NavigateOptions
const machine = (id: string): NavigateOptions =>
  ({
    to: '/computers/$id',
    params: { id },
  }) as NavigateOptions

/** The page of a module: the first that is about it, in the order of the map. */
export function pageOfModule(id: string, modules: readonly ModuleManifest[]): Page | undefined {
  const about = allPages(modules).filter((p) => p.fronts.includes(id))
  // One that is about it alone says more than one it shares.
  return about.sort((a, b) => a.fronts.length - b.fronts.length)[0]
}

const pageOf = (o: Owner | null, modules: readonly ModuleManifest[]): Page | undefined => {
  if (o === null) return undefined
  if (o.kind === 'daedalus') return page('system/updates', modules)
  if (o.kind === 'os') return page('/computers/home', modules)
  return o.kind === 'module'
    ? (pageOfModule(o.id, modules) ?? pageOfModule(o.id.replace(/-mcp$/, ''), modules))
    : undefined
}

/** Where a service is looked at, null when it has no page of its own. */
export function ownerTo(
  o: Owner | null,
  modules: readonly ModuleManifest[],
): NavigateOptions | null {
  if (o?.kind === 'app') return app(o.id)
  return pageOf(o, modules)?.to ?? null
}

const KEEPS: Record<Concern['kind'], string> = {
  service: '/logs',
  unit: '/logs',
  alert: 'monitoring/alerts',
  disk: 'system/disks',
  backup: 'system/backups',
  job: 'monitoring/jobs',
  computer: '/computers',
}

type Seen = { to: NavigateOptions; place: PlaceId; label: string }

/** Where what is wrong is looked at. */
export function concernTo(c: Concern, v: Verdict, modules: readonly ModuleManifest[]): Seen {
  if (c.owner?.kind === 'app') return { to: app(c.owner.id), place: 'apps', label: 'See the app' }
  const computer = c.kind === 'computer' ? v.computers.find((x) => x.name === c.name) : undefined
  if (computer !== undefined)
    return { to: machine(computer.id), place: 'computers', label: 'See the computer' }
  // A pool's own trouble is its space, a drive's its health.
  const drive = /^(\/dev\/)?(sd|nvme)/.test(c.name)
  const keeps = c.kind === 'disk' && !drive ? 'system/pools' : KEEPS[c.kind]
  const at = pageOf(c.owner, modules) ?? page(keeps, modules) ?? page('/logs', modules)
  if (at === undefined) return { to: { to: '/logs' }, place: 'computers', label: 'See its logs' }
  if (at.key === '/logs')
    return {
      to: { to: '/logs', search: { find: c.name } } as NavigateOptions,
      place: 'computers',
      label: 'See its logs',
    }
  const place = placeOf(at.key)[0].id
  // What the home's own computer does is under Computers.
  return { to: at.to, place: place === 'here' ? 'computers' : place, label: `See ${at.label}` }
}

export type PlaceDots = Partial<Record<PlaceId, { tone: 'warn' | 'bad'; label: string }>>

/** The bar's dots, from the one verdict: Home for the whole, a place for what is looked at there. */
export function placeDots(v: Verdict | null, modules: readonly ModuleManifest[]): PlaceDots {
  const dots: PlaceDots = {}
  for (const c of v?.home.concerns ?? []) {
    const { place } = concernTo(c, v as Verdict, modules)
    const tone = c.status === 'down' ? 'bad' : 'warn'
    const label = `${c.name}: ${c.says}`
    for (const id of ['home', place] as const)
      if (dots[id] === undefined || (tone === 'bad' && dots[id].tone === 'warn'))
        dots[id] = { tone, label }
  }
  return dots
}

/* ── what happened ────────────────────────────────────────────────────── */

/** Whose mark a row wears: the service that has the part's name, else what the part belongs to. */
export function faceOf(
  about: { name: string; owner: Owner | null } | undefined,
  modules: readonly ModuleManifest[],
): Owner | null {
  const owner = about?.owner ?? null
  if (owner?.kind !== 'module') return owner
  const own = servicesOf(modules).find((s) => s.module === owner.id && s.id === about?.name)
  return own === undefined ? owner : { ...owner, id: own.id }
}

/** The service a part belongs to, as its page is called: its own name, else its module's first. */
export function serviceNamed(
  about: { name: string; owner: Owner | null },
  modules: readonly ModuleManifest[],
): string {
  const { name, owner } = about
  if (owner?.kind !== 'module') return owner?.name ?? called(name)
  const its = servicesOf(modules).filter((s) => s.module === owner.id)
  return (its.find((s) => s.id === name) ?? its[0])?.name ?? called(owner.id)
}

const named = (e: Happened, modules: readonly ModuleManifest[]): string => {
  const [first, ...rest] = e.about
  if (first === undefined) return e.kind === 'settings' ? 'Settings' : homeComputer()
  const name = e.kind === 'computer' ? first.name : serviceNamed(first, modules)
  return rest.length === 0 ? name : `${name} and ${String(rest.length)} more`
}
const VERSION = /^v?\d+\.\d/

/** What happened to what a row is about. */
export function whatOf(e: Happened): string {
  const to = e.about.length === 1 ? e.about[0]?.to : null
  switch (`${e.kind} ${e.went}`) {
    case 'update done':
      return to != null && VERSION.test(to)
        ? `Updated to ${/\d+(\.\d+)+/.exec(to)?.[0] ?? to}`
        : 'Updated'
    case 'update failed':
      return 'The update failed'
    case 'update going':
      return 'Updating'
    case 'deploy done':
      return 'A new version went live'
    case 'deploy failed':
      return 'The new version did not answer'
    case 'build done':
      return 'A new version was built'
    case 'build failed':
      return 'A build failed'
    case 'build going':
      return 'A new version is being built'
    case 'computer done':
      return 'Joined'
    case 'restart done':
      return e.about.length === 0 ? 'Started' : 'Stopped, and was started again'
    case 'settings done':
      return 'Changes applied'
    default:
      return e.says
  }
}

/** A row of what happened: what it was about, then what of it. */
export const lineOf = (e: Happened, modules: readonly ModuleManifest[]) => ({
  name: named(e, modules),
  what: whatOf(e),
})

/**
 * What happened, without the build of a version whose going live is listed too: that is one thing to
 * a person. The app's own What changed has both.
 */
export function told(events: readonly Happened[]): Happened[] {
  const version = (e: Happened) => `${e.about[0]?.name ?? ''} ${e.about[0]?.to ?? ''}`
  const live = new Set(events.filter((e) => e.kind === 'deploy').map(version))
  return events.filter((e) => !(e.kind === 'build' && e.went === 'done' && live.has(version(e))))
}

export type Told = 'all' | 'updates' | 'apps' | 'settings'
export const TOLD: readonly { value: Told; label: string }[] = [
  { value: 'all', label: 'All' },
  { value: 'updates', label: 'Updates' },
  { value: 'apps', label: 'Your apps' },
  { value: 'settings', label: 'Settings' },
]
export function isTold(e: Happened, as: Told): boolean {
  if (as === 'updates') return e.kind === 'update'
  if (as === 'apps') return e.kind === 'build' || e.kind === 'deploy'
  return as === 'all' || e.kind === 'settings'
}

export function happenedTo(
  e: Happened,
  modules: readonly ModuleManifest[],
): NavigateOptions | null {
  const [first] = e.about
  const name = first?.owner?.kind === 'app' ? first.owner.id : first?.name
  switch (e.kind) {
    case 'build':
      return name === undefined || e.id === null
        ? null
        : { to: '/apps/$name/builds/$id', params: { name, id: e.id } }
    case 'deploy':
      return name === undefined ? null : app(name, 'deployments')
    case 'computer':
      return e.id === null ? { to: '/computers' } : machine(e.id)
    case 'settings':
      return page('settings:repository', modules)?.to ?? null
    default:
      return (
        ownerTo(first?.owner ?? null, modules) ??
        page(e.kind === 'update' ? 'system/updates' : '/computers/home', modules)?.to ??
        null
      )
  }
}

/* ── what waits ───────────────────────────────────────────────────────── */

export const WAITS: readonly { title: string; kinds: readonly WaitingKind[] }[] = [
  { title: 'Next restart', kinds: ['restart'] },
  { title: 'Someone asks', kinds: ['computer'] },
  { title: 'Ready', kinds: ['updates', 'changes'] },
  { title: 'Ends soon', kinds: ['ends'] },
  { title: 'To finish', kinds: ['setup'] },
]

/** What one waiting thing is, and the one thing to do about it. */
export function waitingAbout(
  w: Waiting,
  modules: readonly ModuleManifest[],
): { is: string; act: string; to: NavigateOptions | null } {
  const at = (key: string) => page(key, modules)?.to ?? null
  switch (w.kind) {
    case 'restart':
      return {
        is: 'A new system is installed, and part of it only starts when the computer restarts. Everything runs as before until then.',
        act: `Open ${homeComputer()}`,
        to: at('/computers/home'),
      }
    case 'computer':
      return {
        is: 'It runs Daedalus and wants to join. Let it in only if it is yours.',
        act: 'Look at it',
        to: at('/computers/manage'),
      }
    case 'updates':
      return {
        is: 'Newer versions are out. Nothing is updated until you say so.',
        act: 'Open Updates',
        to: at('system/updates'),
      }
    case 'changes':
      return {
        is: 'You changed settings that are saved and not in use yet.',
        act: 'Show the changes',
        to: null,
      }
    case 'ends':
      return {
        is: 'It has an end, and stops working then.',
        act: w.owner?.kind === 'module' ? `Open ${w.owner.name}` : 'Open Accounts',
        to: (w.owner?.kind === 'module' && ownerTo(w.owner, modules)) || at('settings:accounts'),
      }
    case 'setup':
      return {
        is: 'It is on, and one step of setting it up is still to do.',
        act: 'Open Add apps',
        to: { to: '/catalog' },
      }
  }
}

/* ── moments ──────────────────────────────────────────────────────────── */

const day = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()

/** "Today", "Yesterday", "20 Dec", with the year once it is another one. */
export function dayOf(at: number, now: number): string {
  const then = new Date(at * 1000)
  const days = Math.round((day(new Date(now)) - day(then)) / 86_400_000)
  if (days === 0) return 'Today'
  if (days === 1) return 'Yesterday'
  const year = then.getFullYear() !== new Date(now).getFullYear()
  const month = then.toLocaleDateString('en-GB', { month: 'short' }).slice(0, 3)
  return `${String(then.getDate())} ${month}${year ? ` ${String(then.getFullYear())}` : ''}`
}
/** A date somebody else wrote, "2026-09-21" or "09/21/2026", as "21 Sep 2026". */
export function dated(s: string | null): string {
  const t =
    s === null ? Number.NaN : new Date(/^\d{4}-\d\d-\d\d$/.test(s) ? `${s}T12:00` : s).getTime()
  return Number.isNaN(t) ? '—' : dayOf(t / 1000, 0)
}
export const timeOf = (at: number): string =>
  new Date(at * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false })
/** The time of today, the day of before. */
export const whenOf = (at: number, now: number): string => {
  const d = dayOf(at, now)
  return d === 'Today' ? timeOf(at) : d
}

/* ── what could not be read ───────────────────────────────────────────── */

export const UNREAD: Record<Verdict['home']['unread'][number], string> = {
  addresses: 'Whether each address answers',
  alerts: 'the alerts',
  jobs: 'the scheduled jobs',
  disks: 'the disks and second copies',
  computers: 'the computers',
  changes: 'what is changing now',
}

/** Who asked, as a person would say it: a key's name is not one. */
export const whoSaid = (name: string): string =>
  /^claude-code\b/.test(name)
    ? 'Claude Code'
    : /^(gateway|claude|mcp:.*)$/.test(name)
      ? 'Claude'
      : (name.split('@')[0] ?? name)

/** Who asked, and for an assistant which group of tools it used. */
export const askedBy = (who: NonNullable<Happened['who']>): string =>
  who.through ? `${whoSaid(who.name)}, through the ${who.through} tools` : whoSaid(who.name)

/** The names on a certificate without the ones another of them holds: `*.home.me` is `home.me`. */
export const plainNames = (names: string): string =>
  [...new Set(names.split(', ').map((n) => n.replace(/^\*\./, '')))].join(', ')
