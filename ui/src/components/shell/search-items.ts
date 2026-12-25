import type { NavigateOptions } from '@tanstack/react-router'
import {
  Contrast,
  LogOut,
  type LucideIcon,
  Moon,
  PanelLeft,
  Plus,
  ScrollText,
  Server,
  Sun,
} from 'lucide-react'
import { accessoryOf } from '../../lib/agent/accessory'
import { APP_ITEMS } from '../../lib/app-items'
import { type LogSource, logName, logSearch } from '../../lib/log-source'
import type { ModuleManifest } from '../../lib/modules/manifest'
import { allPages, pagesOf, placeOf } from '../../lib/places'
import type { NodeRow } from '../../lib/repo/nodes'
import { ownNow } from '../this-computer/own'
import { appTo, DEVICE_ICON, deviceRows, deviceTo } from './open'

// What Search finds, and in which order. It drops nothing: every page, app, device, log and action is
// here under its everyday words, a weak match is only lower down, and what matches nothing is looked
// for in the logs.

export type Verb = 'theme-light' | 'theme-dark' | 'theme-system' | 'fold'

export type Found = {
  id: string
  group: 'Pages' | 'Apps' | 'Computers' | 'Settings' | 'Logs' | 'Do'
  label: string
  /** What of it: drawn after the label, `lintel › Logs`. */
  sub?: string
  /** Everyday words it also answers to. */
  words: string
  icon: LucideIcon | { app: string }
  go: { to: NavigateOptions } | { href: string } | { verb: Verb }
}

export type SearchData = {
  apps: readonly string[]
  nodes: readonly NodeRow[]
  logs: readonly LogSource[]
}

export function searchItems(
  modules: readonly ModuleManifest[],
  data: SearchData,
  signOut: string | null,
): Found[] {
  const pages = allPages(modules).map((p): Found => {
    const [place, item] = placeOf(p.key)
    const first = pagesOf(item, modules)[0]?.key === p.key
    return {
      id: p.key,
      group: place.id === 'settings' ? 'Settings' : 'Pages',
      label: item.label === 'Overview' ? place.label : item.label,
      ...(first ? {} : { sub: p.label }),
      words: [p.label, item.words, p.words, place.label].join(' '),
      icon: item.icon,
      go: { to: p.to },
    }
  })
  const apps = data.apps.flatMap((name) =>
    APP_ITEMS.map(
      (t): Found => ({
        id: `app:${name}/${t.id}`,
        group: 'Apps',
        label: name,
        ...(t.id === 'overview' ? {} : { sub: t.label }),
        words: `app ${t.words}`,
        icon: { app: name },
        go: { to: appTo(name, t.id) },
      }),
    ),
  )
  const device = (id: string | null, name: string, os: string, words: string) =>
    deviceRows(os, id === null).map(
      (t, i): Found => ({
        id: `device:${id ?? 'own'}/${t.id}`,
        group: 'Computers',
        label: name,
        ...(i === 0 ? {} : { sub: t.label }),
        words: `${words} ${os} device computer ${t.words}`,
        icon: DEVICE_ICON[os] ?? Server,
        go: { to: deviceTo(id, t.id) },
      }),
    )
  const own = ownNow()
  const devices = data.nodes.flatMap((n) => {
    const watch = accessoryOf(n)
    return [
      ...(n.id === own?.id ? [] : device(n.id, n.name, n.os, `${n.hostname} ${n.netName}`)),
      ...(watch === null ? [] : device(watch.id, watch.name, 'watchos', 'watch')),
    ]
  })
  const logs = data.logs.map(
    (s): Found => ({
      id: `log:${JSON.stringify(s)}`,
      group: 'Logs',
      label: logName(s),
      words: `logs ${Object.keys(s)[0] ?? ''} service`,
      icon: ScrollText,
      go: { to: { to: '/logs', search: logSearch(s) } },
    }),
  )
  const act = (
    id: string,
    label: string,
    words: string,
    icon: LucideIcon,
    go: Found['go'],
  ): Found => ({ id: `do:${id}`, group: 'Do', label, words, icon, go })
  return [
    ...pages,
    ...apps,
    ...(own === null ? [] : device(null, own.name, own.os, 'this computer iphone here')),
    ...devices,
    act('add', 'Add an app', 'create new deploy repository', Plus, { to: { to: '/apps/new' } }),
    act('light', 'Use the light theme', 'appearance day', Sun, { verb: 'theme-light' }),
    act('dark', 'Use the dark theme', 'appearance night', Moon, { verb: 'theme-dark' }),
    act('system', 'Follow the system theme', 'appearance auto', Contrast, { verb: 'theme-system' }),
    act('fold', 'Fold the bar', 'sidebar collapse expand navigation', PanelLeft, { verb: 'fold' }),
    ...(signOut === null
      ? []
      : [act('out', 'Sign out', 'log out logout', LogOut, { href: signOut })]),
    ...logs,
  ]
}

/** How well a word is met by a text: its start, a word's start, inside it, or not at all. */
function met(text: string, q: string): number {
  if (text === q) return 5
  if (text.startsWith(q)) return 4
  const at = text.indexOf(q)
  if (at < 0) return 0
  return /[^\p{L}\p{N}]/u.test(text.charAt(at - 1)) ? 3 : 1.5
}

/** An abbreviation: made of the starts of the text's words, in order. Letters merely found on the way are not one. */
function shortFor(words: readonly string[], q: string): boolean {
  if (q === '') return true
  return words.some((word, i) => {
    for (let n = 1; n <= q.length && word.startsWith(q.slice(0, n)); n++)
      if (shortFor(words.slice(i + 1), q.slice(n))) return true
    return false
  })
}

/** Every item that answers all the words, best first. */
export function find(items: readonly Found[], query: string): Found[] {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean)
  if (words.length === 0) return []
  const scored: { item: Found; s: number }[] = []
  for (const item of items) {
    const label = item.label.toLowerCase()
    const starts = label.split(/[^\p{L}\p{N}]+/u).filter(Boolean)
    const sub = item.sub?.toLowerCase() ?? ''
    const more = item.words.toLowerCase()
    let s = item.sub === undefined ? 0.4 : 0
    const all = words.every((w) => {
      const best = Math.max(
        met(label, w),
        met(sub, w) * 0.95,
        met(more, w) * 0.5,
        w.length > 1 && shortFor(starts, w) ? 0.3 : 0,
      )
      s += best
      return best > 0
    })
    // A log's raw name comes after a page that only speaks of it.
    if (all) scored.push({ item, s: item.group === 'Logs' ? s * 0.4 : s })
  }
  return scored.sort((a, b) => b.s - a.s).map((x) => x.item)
}

/** The last thing offered for any words: the logs that say them. */
export const inLogs = (query: string): Found => ({
  id: 'logs?',
  group: 'Logs',
  label: `Look for “${query}” in the logs`,
  words: '',
  icon: ScrollText,
  go: { to: { to: '/logs', search: { find: query } } },
})
