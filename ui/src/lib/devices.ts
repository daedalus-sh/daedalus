import { accessoryOf } from './agent/accessory.ts'
import { isLightOs } from './agent/light.ts'
import type { NodeRow } from './repo/nodes'

// What a device's page holds, by the system it runs: the same items whether it is read from the
// server or is the computer the app runs on.

export type DeviceTab = 'overview' | 'work' | 'machine' | 'software' | 'log' | 'settings'
export type DevicePart =
  | 'health'
  | 'memory'
  | 'storage'
  | 'hardware'
  | 'graphics'
  | 'software'
  | 'setup'

type Item = { id: DeviceTab; label: string; words: string }

const OVERVIEW: Item = { id: 'overview', label: 'Overview', words: 'battery awake asleep' }
const SETTINGS: Item = {
  id: 'settings',
  label: 'Settings',
  words: 'name rename update remove awake switch connection vpn tunnel',
}
const LOG: Item = { id: 'log', label: 'Log', words: 'errors warnings' }
const COMPUTER: Item[] = [
  OVERVIEW,
  { id: 'work', label: 'Work', words: 'claude sessions runners builds games models lemonade' },
  {
    id: 'machine',
    label: 'Details',
    words:
      'processor memory storage disks hardware graphics software updates browsers temperature setup ports dns ssh sharing firewall startup',
  },
]

/** `own`: the computer the app runs on, whose log is read here alone. */
export function deviceItems(os: string, own = false): readonly Item[] {
  if (os === 'watchos') return [OVERVIEW]
  if (isLightOs(os))
    return [
      OVERVIEW,
      { id: 'software', label: os === 'ipados' ? 'iPadOS' : 'iOS', words: 'version update' },
      SETTINGS,
    ]
  return own ? [...COMPUTER, LOG, SETTINGS] : [...COMPUTER, SETTINGS]
}

export function deviceParts(os: string): readonly { id: DevicePart; label: string }[] {
  return [
    { id: 'health', label: 'Health' },
    { id: 'memory', label: 'Memory' },
    { id: 'storage', label: 'Storage' },
    { id: 'hardware', label: 'Hardware' },
    ...(os === 'windows' ? [{ id: 'graphics', label: 'Graphics' } as const] : []),
    { id: 'software', label: 'Software' },
    { id: 'setup', label: 'Setup' },
  ]
}

export const deviceTab = (os: string, own: boolean, tab: string | undefined): DeviceTab =>
  deviceItems(os, own).find((t) => t.id === tab)?.id ?? 'overview'

export const devicePart = (os: string, part: string | undefined): DevicePart =>
  deviceParts(os).find((p) => p.id === part)?.id ?? 'health'

export type DeviceSearch = { tab?: string; part?: string; santree?: 'on' }

/** `santree`: opened from the machine itself, to confirm it (agent settings.rs `confirm_url`). */
export function deviceSearch(search: Record<string, unknown>): DeviceSearch {
  return {
    ...(typeof search.tab === 'string' ? { tab: search.tab } : {}),
    ...(typeof search.part === 'string' ? { part: search.part } : {}),
    ...(search.santree === 'on' ? { santree: 'on' as const } : {}),
  }
}

/** What a page draws of the devices: "last seen" moves on every read and is none of it. */
export const nodesKey = (nodes: readonly NodeRow[]): string =>
  nodes
    .map((n) =>
      [n.id, n.name, n.os, n.state, n.connected, n.claude?.sessions, accessoryOf(n)?.name].join(),
    )
    .join(';')

/** What one page of a device asks the server for: the lists only the page that draws them. */
export function reportOf(id: string, os: string, tab: DeviceTab, part: DevicePart) {
  const machine = tab === 'machine'
  return {
    id,
    board: machine && part === 'hardware' && os !== 'macos',
    browsers: machine && part === 'software',
    macos: machine && part === 'software' && os === 'macos',
    ios: isLightOs(os) && tab === 'software',
  }
}
