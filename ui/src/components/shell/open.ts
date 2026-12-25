import { type NavigateOptions, useMatches } from '@tanstack/react-router'
import {
  ArrowDownToLine,
  Cpu,
  Laptop,
  type LucideIcon,
  Monitor,
  PanelTop,
  ScrollText,
  SlidersHorizontal,
  Smartphone,
  SquareTerminal,
  Tablet,
  Watch,
} from 'lucide-react'
import { useMemo } from 'react'
import { accessoryOf } from '../../lib/agent/accessory'
import {
  type AppTab,
  appItems,
  isServiceTab,
  SERVICE_ITEMS,
  type ServiceTab,
} from '../../lib/app-items'
import { type DevicePart, type DeviceTab, deviceItems, deviceTab } from '../../lib/devices'
import { markOf } from '../../lib/marks'
import type { ModuleManifest } from '../../lib/modules/manifest'
import { HERE, itemsOf, type Page, PLACES, type Place, placeOf, servicesOf } from '../../lib/places'
import type { NodeRow } from '../../lib/repo/nodes'
import { SERVICES } from '../../lib/services'
import { isAlone, ownNow, useOwn } from '../this-computer/own'

// What is open: its place, and below the places the thing the page is inside of, with that thing's
// items. The bar, the phone's title and the keys draw from this one answer.

/** Where the open page stands, as the router says it. */
export type At =
  | { kind: 'page'; key: string; sub?: string; lost?: boolean }
  | {
      kind: 'app'
      name: string
      tab: AppTab
      icon: boolean
      postgres: boolean
      vpn: boolean
      build?: string
    }
  | { kind: 'service'; id: string; tab: ServiceTab; off?: boolean }
  | {
      kind: 'device'
      /** Null: the one the app runs on, at its own address. */
      id: string | null
      name: string
      os: string
      tab: DeviceTab
    }

export type Row = {
  id: string
  label: string
  icon: LucideIcon
  to: NavigateOptions
  on: boolean
  /** The pages it holds, for its dot. */
  pages: readonly Page[]
}
export type Up = { label: string; to: NavigateOptions }
export type Open = {
  place: Place
  thing: {
    name: string
    /** An app's own picture, a service's mark, or an icon. */
    face: { app: string; icon: boolean } | { mark: string } | { icon: LucideIcon }
    to: NavigateOptions
    /** A place's own items stand under its row already named: no name needed when folded. */
    place: boolean
    rows: Row[]
  } | null
  /** What is above this page, the nearest last. */
  up: Up[]
  title: string
  /** The thing's first page, where a phone lists its items. */
  root: boolean
  /** It is the device the app runs on. */
  own: boolean
  /** No page lives at the address: no place is open. */
  lost?: boolean
}

export const DEVICE_ICON: Record<string, LucideIcon> = {
  windows: Monitor,
  linux: Monitor,
  macos: Laptop,
  ios: Smartphone,
  ipados: Tablet,
  watchos: Watch,
}

const TAB_ICON: Record<DeviceTab, LucideIcon> = {
  overview: PanelTop,
  work: SquareTerminal,
  machine: Cpu,
  software: ArrowDownToLine,
  log: ScrollText,
  settings: SlidersHorizontal,
}

/** Null is the device the app runs on, which has one address of its own. */
export function deviceTo(id: string | null, tab?: DeviceTab, part?: DevicePart): NavigateOptions {
  const search = {
    ...(tab === undefined || tab === 'overview' ? {} : { tab }),
    ...(part === undefined || part === 'health' ? {} : { part }),
  }
  return id === null || id === ownNow()?.id
    ? { to: '/this-computer', search }
    : { to: '/computers/$id', params: { id }, search }
}
export const appTo = (name: string, tab: AppTab = 'overview'): NavigateOptions => ({
  to: '/apps/$name',
  params: { name },
  search: { tab },
})

export const serviceTo = (id: string, tab?: ServiceTab): NavigateOptions => ({
  to: '/services/$id',
  params: { id },
  search: tab === undefined || tab === 'overview' ? {} : { tab },
})

/** What a device's page holds, as Search offers it. */
export const deviceRows = (os: string, own: boolean) =>
  deviceItems(os, own).map((t) => ({ ...t, icon: TAB_ICON[t.id] }))

/** Where a place opens: its first item's first page. */
export function rootOf(place: Place, modules: readonly ModuleManifest[]): Page {
  return itemsOf(place, modules)[0]?.pages[0] as Page
}

const placed = (id: string) => PLACES.find((p) => p.id === id) as Place

/** `alone`: only the device's own page can be opened, so nothing is above it. */
export function openOf(at: At, modules: readonly ModuleManifest[], alone = false): Open {
  if (at.kind === 'page') {
    const [held, item] = placeOf(at.key)
    // The computer that keeps the home is a thing in Computers.
    const inside = held === HERE
    const place = inside ? placed('computers') : held
    const rows = itemsOf(held, modules).map(
      ({ item: it, pages }): Row => ({
        id: it.id,
        label: it.label,
        icon: it.icon,
        to: (pages[0] as Page).to,
        on: it === item,
        pages,
      }),
    )
    const root = rootOf(held, modules)
    const here = rows.find((r) => r.on)
    // The groups of the Apps page are one page: its chips pick one.
    const group = place.id === 'apps' && at.sub === undefined && at.key.startsWith('apps:')
    const first = group || here?.id === rows[0]?.id
    const up: Up[] = inside ? [{ label: place.label, to: rootOf(place, modules).to }] : []
    if (!first) up.push({ label: held.label, to: root.to })
    if (at.sub !== undefined && here !== undefined)
      up.push({ label: first ? held.label : here.label, to: here.to })
    return {
      place,
      thing:
        // Home's other pages are reached from its parts, the groups of Apps from its chips.
        rows.length < 2 || held.id === 'home' || held.id === 'apps'
          ? null
          : {
              name: held.label,
              face: { icon: held.icon },
              to: root.to,
              place: !inside,
              rows,
            },
      up,
      ...(at.lost === true ? { lost: true } : {}),
      title: at.sub ?? (first ? held.label : item.label),
      root: (group || at.key === root.key) && at.sub === undefined,
      own: false,
    }
  }
  if (at.kind === 'service') {
    const on = servicesOf(modules).find((x) => x.id === at.id)
    const s = on ?? SERVICES.find((x) => x.id === at.id)
    const name = s?.name ?? at.id
    const [place, item] = placeOf(`service:${at.id}`)
    const root = at.tab === 'overview'
    const group = itemsOf(place, modules).find((x) => x.item === item)?.pages[0]
    const up: Up[] = [{ label: place.label, to: rootOf(place, modules).to }]
    // What does not exist is in no group, and has no first page to go up to.
    if (s !== undefined) {
      if (group !== undefined) up.push({ label: item.label, to: group.to })
      if (!root) up.push({ label: name, to: serviceTo(at.id) })
    }
    const mark = markOf(at.id, s?.logo)
    const items = SERVICE_ITEMS.filter(
      (t) => on?.off === false || t.id === 'overview' || t.id === 'settings',
    )
    return {
      place,
      // What is switched off and has no page is its switch alone.
      thing:
        on === undefined || at.off === true
          ? null
          : {
              name,
              face: mark === null ? { icon: item.icon } : { mark },
              to: serviceTo(at.id),
              place: false,
              rows: items.map(
                (t): Row => ({
                  id: t.id,
                  label: t.label,
                  icon: t.icon,
                  to: serviceTo(at.id, t.id),
                  on: t.id === at.tab,
                  pages: [],
                }),
              ),
            },
      up,
      title: root ? name : (SERVICE_ITEMS.find((t) => t.id === at.tab)?.label ?? name),
      root,
      own: false,
    }
  }
  const app = at.kind === 'app'
  const place = placed(app ? 'apps' : 'computers')
  const items = app ? appItems(at) : deviceRows(at.os, at.id === null)
  const to = app ? appTo(at.name) : deviceTo(at.id)
  const all = items.map(
    (t): Row => ({
      id: t.id,
      label: t.label,
      icon: t.icon,
      to: app ? appTo(at.name, t.id as AppTab) : deviceTo(at.id, t.id as DeviceTab),
      on: t.id === at.tab,
      pages: [],
    }),
  )
  // A watch is one page: nothing to list.
  const rows = all.length < 2 ? [] : all
  const root = at.tab === items[0]?.id
  const up: Up[] = alone ? [] : [{ label: place.label, to: rootOf(place, modules).to }]
  if (!root) up.push({ label: at.name, to })
  const build = app ? at.build : undefined
  if (build !== undefined) up.push({ label: 'What changed', to: appTo(at.name, 'deployments') })
  return {
    place,
    thing: {
      name: at.name,
      face: app ? { app: at.name, icon: at.icon } : { icon: DEVICE_ICON[at.os] ?? Monitor },
      to,
      place: false,
      rows,
    },
    up,
    title: build ?? (root ? at.name : (rows.find((r) => r.on)?.label ?? at.name)),
    root,
    own: at.kind === 'device' && at.id === null,
  }
}

// A build's page does not say whether its app has a picture; the app's own page did.
const PICTURED = new Map<string, boolean>()
function pictured(name: string, says: boolean | undefined): boolean {
  if (says !== undefined) PICTURED.set(name, says)
  return PICTURED.get(name) ?? true
}

type Match = {
  routeId: string
  params: unknown
  search: unknown
  loaderData?: unknown
  status?: string
}

export function atOf(matches: readonly Match[]): At {
  const m = matches.at(-1)
  const search = (m?.search ?? {}) as { tab?: string }
  const params = (m?.params ?? {}) as Record<
    'name' | 'category' | 'id' | 'page',
    string | undefined
  >
  switch (m?.routeId) {
    case '/problems':
    case '/waiting':
    case '/lately':
    case '/computers/roles':
    case '/computers/tools':
    case '/computers/manage':
    case '/catalog':
    case '/profile':
    case '/logs':
      return { kind: 'page', key: m.routeId }
    case '/computers/':
      return { kind: 'page', key: '/computers' }
    case '/computers/$id':
    case '/this-computer': {
      // Removed while its page was open: nothing of it is left to list.
      if (m.status === 'notFound') return { kind: 'page', key: '/computers' }
      const d = m.loaderData as { name: string; os: string } | undefined
      const own = m.routeId === '/this-computer'
      return {
        kind: 'device',
        id: own ? null : (params.id ?? ''),
        name: d?.name ?? '',
        os: d?.os ?? '',
        tab: deviceTab(d?.os ?? '', own, search.tab),
      }
    }
    case '/computers/home/':
      return { kind: 'page', key: '/computers/home' }
    case '/computers/home/$page':
      return { kind: 'page', key: `/computers/home/${params.page ?? ''}` }
    case '/apps/':
      return { kind: 'page', key: `apps:${search.tab ?? 'apps'}` }
    case '/services/$id':
      return {
        kind: 'service',
        id: params.id ?? '',
        tab: isServiceTab(search.tab) ? search.tab : 'overview',
        off: ((m.loaderData as { off?: unknown } | undefined)?.off ?? null) !== null,
      }
    case '/apps/new':
      return { kind: 'page', key: '/catalog', sub: 'An app you made' }
    case '/apps/offbox/$id': {
      const d = m.loaderData as { site?: { name: string } } | undefined
      return { kind: 'page', key: 'apps:apps', sub: d?.site?.name ?? params.id ?? '' }
    }
    case '/settings':
      return { kind: 'page', key: `settings:${search.tab ?? 'general'}` }
    case '/apps/$name':
    case '/apps_/$name/builds/$id': {
      if (m.status === 'notFound') return { kind: 'page', key: 'apps:apps' }
      const d = m.loaderData as
        | { app: { postgres: boolean; egressContainer: string | null; hasIcon?: boolean } | null }
        | null
        | undefined
      const name = params.name ?? ''
      const build = m.routeId === '/apps/$name' ? undefined : 'Build'
      return {
        kind: 'app',
        name,
        tab:
          build === undefined ? ((search.tab as AppTab | undefined) ?? 'overview') : 'deployments',
        icon: pictured(name, d?.app?.hasIcon),
        postgres: d?.app?.postgres === true,
        vpn: (d?.app?.egressContainer ?? null) !== null,
        ...(build === undefined ? {} : { build }),
      }
    }
    case '/c/$category': {
      const d = m.loaderData as { tab: string } | undefined
      return { kind: 'page', key: `${params.category ?? ''}/${d?.tab ?? search.tab ?? ''}` }
    }
    case '/':
      return { kind: 'page', key: '/' }
    default:
      return { kind: 'page', key: '/', lost: true }
  }
}

/** A device by its id, a phone's watch too; null for one this server does not know. */
export function deviceOf(
  nodes: readonly NodeRow[],
  id: string,
): { name: string; os: string } | null {
  for (const n of nodes) {
    if (n.id === id) return { name: n.name, os: n.os }
    const watch = accessoryOf(n)
    if (watch?.id === id) return { name: watch.name, os: 'watchos' }
  }
  return null
}

export function useOpen(modules: readonly ModuleManifest[]): Open {
  const at = useMatches({ select: (m) => atOf(m as readonly Match[]), structuralSharing: true })
  const alone = isAlone(useOwn())
  return useMemo(() => openOf(at, modules, alone), [at, modules, alone])
}
