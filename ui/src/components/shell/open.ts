import { type NavigateOptions, useMatches } from '@tanstack/react-router'
import {
  ArrowDownToLine,
  Bot,
  CircuitBoard,
  Cpu,
  Globe,
  Gpu,
  HardDrive,
  Laptop,
  LayoutGrid,
  type LucideIcon,
  MemoryStick,
  Monitor,
  Package,
  PanelTop,
  Smartphone,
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
import { markOf } from '../../lib/marks'
import type { ModuleManifest } from '../../lib/modules/manifest'
import { itemsOf, type Page, PLACES, type Place, placeOf, servicesOf } from '../../lib/places'
import type { NodeRow } from '../../lib/repo/nodes'
import { nodeTabsFor } from '../../modules/system/view/node'

// What is open: its place, and below the places the thing the page is inside of, with that thing's
// items. The bar, the phone's title and the keys draw from this one answer.

/** Where the open page stands, as the router says it. */
export type At =
  | { kind: 'page'; key: string; sub?: string }
  | {
      kind: 'app'
      name: string
      tab: AppTab
      icon: boolean
      postgres: boolean
      vpn: boolean
      build?: string
    }
  | { kind: 'service'; id: string; tab: ServiceTab }
  | { kind: 'machine'; id: string; name: string; os: string; tab: string }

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
}

export const DEVICE_ICON: Record<string, LucideIcon> = {
  windows: Monitor,
  linux: Monitor,
  macos: Laptop,
  ios: Smartphone,
  ipados: Tablet,
  watchos: Watch,
}

const MACHINE_ICON: Record<string, LucideIcon> = {
  host: PanelTop,
  memory: MemoryStick,
  disks: HardDrive,
  build: Cpu,
  board: CircuitBoard,
  graphics: Gpu,
  software: Package,
  updates: ArrowDownToLine,
  macos: ArrowDownToLine,
  ios: ArrowDownToLine,
  apps: LayoutGrid,
  claude: Bot,
  browsers: Globe,
}

export const machineTo = (id: string, tab?: string): NavigateOptions => ({
  to: '/c/$category',
  params: { category: 'system' },
  search: tab === undefined ? { machine: id } : { machine: id, tab },
})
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

export const machineItems = (os: string) =>
  nodeTabsFor(os).map((t) => ({
    id: t.id,
    label: t.id === 'host' ? 'Overview' : t.id === 'build' ? 'Hardware' : t.label,
    icon: MACHINE_ICON[t.id] ?? PanelTop,
  }))

/** Where a place opens: its first item's first page. */
export function rootOf(place: Place, modules: readonly ModuleManifest[]): Page {
  return itemsOf(place, modules)[0]?.pages[0] as Page
}

const placed = (id: string) => PLACES.find((p) => p.id === id) as Place

export function openOf(at: At, modules: readonly ModuleManifest[]): Open {
  if (at.kind === 'page') {
    const [place, item] = placeOf(at.key)
    const rows = itemsOf(place, modules).map(
      ({ item: it, pages }): Row => ({
        id: it.id,
        label: it.label,
        icon: it.icon,
        to: (pages[0] as Page).to,
        on: it === item,
        pages,
      }),
    )
    const root = rootOf(place, modules)
    const here = rows.find((r) => r.on)
    // The groups of the Apps page are one page: its chips pick one.
    const group = place.id === 'apps' && at.sub === undefined && at.key.startsWith('apps:')
    const first = group || here?.id === rows[0]?.id
    const up: Up[] = first ? [] : [{ label: place.label, to: root.to }]
    if (at.sub !== undefined && here !== undefined)
      up.push({ label: first ? place.label : here.label, to: here.to })
    return {
      place,
      thing:
        // Home's other pages are reached from its parts, the groups of Apps from its chips.
        rows.length < 2 || place.id === 'home' || place.id === 'apps'
          ? null
          : { name: place.label, face: { icon: place.icon }, to: root.to, place: true, rows },
      up,
      title: at.sub ?? (first ? place.label : item.label),
      root: (group || at.key === root.key) && at.sub === undefined,
    }
  }
  if (at.kind === 'service') {
    const s = servicesOf(modules).find((x) => x.id === at.id)
    const name = s?.name ?? at.id
    const [place, item] = placeOf(`service:${at.id}`)
    const root = at.tab === 'overview'
    const group = itemsOf(place, modules).find((x) => x.item === item)?.pages[0]
    const up: Up[] = [{ label: place.label, to: rootOf(place, modules).to }]
    if (group !== undefined) up.push({ label: item.label, to: group.to })
    if (!root) up.push({ label: name, to: serviceTo(at.id) })
    const mark = markOf(at.id)
    const items = SERVICE_ITEMS.filter(
      (t) => s?.off !== true || t.id === 'overview' || t.id === 'settings',
    )
    return {
      place,
      thing: {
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
    }
  }
  const app = at.kind === 'app'
  const place = placed(app ? 'apps' : 'devices')
  const items = app ? appItems(at) : machineItems(at.os)
  const to = app ? appTo(at.name) : machineTo(at.id)
  const rows = items.map(
    (t): Row => ({
      id: t.id,
      label: t.label,
      icon: t.icon,
      to: app ? appTo(at.name, t.id as AppTab) : machineTo(at.id, t.id),
      on: t.id === at.tab,
      pages: [],
    }),
  )
  const root = at.tab === items[0]?.id
  const up: Up[] = [{ label: place.label, to: rootOf(place, modules).to }]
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
  }
}

// A build's page does not say whether its app has a picture; the app's own page did.
const PICTURED = new Map<string, boolean>()
function pictured(name: string, says: boolean | undefined): boolean {
  if (says !== undefined) PICTURED.set(name, says)
  return PICTURED.get(name) ?? true
}

type Match = { routeId: string; params: unknown; search: unknown; loaderData?: unknown }

/** A page no route claims stands in Home. */
export function atOf(matches: readonly Match[]): At {
  const m = matches.at(-1)
  const search = (m?.search ?? {}) as { tab?: string }
  const params = (m?.params ?? {}) as { name?: string; category?: string; id?: string }
  switch (m?.routeId) {
    case '/problems':
    case '/waiting':
    case '/lately':
    case '/devices':
    case '/catalog':
    case '/profile':
    case '/logs':
      return { kind: 'page', key: m.routeId }
    case '/apps/':
      return { kind: 'page', key: `apps:${search.tab ?? 'apps'}` }
    case '/services/$id':
      return {
        kind: 'service',
        id: params.id ?? '',
        tab: isServiceTab(search.tab) ? search.tab : 'overview',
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
      const d = m.loaderData as
        | {
            tab: string
            machine: string | null
            nodes: NodeRow[]
            nodeOs: string | null
            nodeTab: string | null
          }
        | undefined
      if (d?.machine != null)
        return {
          kind: 'machine',
          id: d.machine,
          name: machineName(d.nodes, d.machine),
          os: d.nodeOs ?? '',
          tab: d.nodeTab ?? 'host',
        }
      return { kind: 'page', key: `${params.category ?? ''}/${d?.tab ?? search.tab ?? ''}` }
    }
    default:
      return { kind: 'page', key: '/' }
  }
}

export function machineName(nodes: readonly NodeRow[], id: string): string {
  for (const n of nodes) {
    if (n.id === id) return n.name
    const watch = accessoryOf(n)
    if (watch?.id === id) return watch.name
  }
  return 'Unknown device'
}

export function useOpen(modules: readonly ModuleManifest[]): Open {
  const at = useMatches({ select: (m) => atOf(m as readonly Match[]), structuralSharing: true })
  return useMemo(() => openOf(at, modules), [at, modules])
}
