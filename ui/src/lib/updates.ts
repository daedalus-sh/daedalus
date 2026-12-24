import type { UpdatesData } from '../modules/system/data/updates'
import { called } from './called'
import type { ReleaseNote, VersionGap } from './dashboard/github'
import { rowKey } from './dashboard/service-groups'
import type { UpdateRow } from './dashboard/update-rows'
import { ceremonyFor } from './image-ceremony'
import { markOf } from './marks'

// The versions of what runs, in words: what each is called, what is newer, what to read first.

export type Pin = {
  key: string
  row: UpdateRow
  name: string
  /** What it is part of, when that is not its own name. */
  of: string | null
  icon: string | null
  /** The version that runs, and the one it would move to. */
  from: string
  to: string
  behind: boolean
  /** Newer, but moving it is not one press. */
  held: boolean
  /** It takes something down, or it is a new major version. */
  careful: boolean
}

/** `v3.4.3` is said `3.4.3`. */
export const plain = (v: string): string => v.replace(/^v(?=\d)/, '')
/** The number in a tag: `v3.15.3-slim` is version 3.15.3. */
export const numberOf = (v: string): string => /^v?(\d[\d.]*\d|\d)/.exec(v)?.[1] ?? v
/** A version by its number alone: `2026.12.1-java25` is 2026.12.1. A commit stays whole. */
export const shortOf = (v: string): string => (/^v?\d+\.\d/.test(v) ? numberOf(v) : plain(v))
const majorOf = (v: string): string | null => /^v?(\d+)\./.exec(v)?.[1] ?? null

export const isBehind = (r: UpdateRow): boolean =>
  r.verdict === 'tag-moved' || r.verdict === 'newer-tag'

function pinOf(row: UpdateRow, name: string, of: string | null, icon: string | null): Pin {
  const from = plain(row.running.version ?? row.tag ?? 'unknown')
  const newer = row.target ?? row.freshness?.newerTag ?? null
  const same = newer === null || newer === row.tag
  // `3.14.11-slim` to `3.15.3-slim` is said without what stays.
  const short = !same && numberOf(from) !== numberOf(newer)
  const major = majorOf(row.tag ?? '')
  return {
    key: rowKey(row),
    row,
    name,
    of,
    icon: markOf(row.container) ?? icon,
    // `19.0-alpine` is version 19.0: what follows the number is how it was built.
    from: short ? numberOf(from) : from.replace(/^(\d[\d.]*)-.*$/, '$1'),
    to: same
      ? (row.freshness?.remoteVersion ?? 'a new build')
      : short
        ? numberOf(newer)
        : plain(newer),
    behind: isBehind(row),
    held: !row.updatable,
    careful:
      ceremonyFor({ ...row, tag: row.tag ?? '' }, row.target) !== null ||
      (!same && major !== null && majorOf(newer) !== null && majorOf(newer) !== major),
  }
}

/** Every version the server keeps: what is behind first, then by name. */
export function pinsOf(d: UpdatesData): Pin[] {
  const rows = new Map([...d.rows, ...d.manual].map((r) => [rowKey(r), r]))
  const pins = d.groups.flatMap((g) => {
    const all = g.members.flatMap((k) => rows.get(k) ?? [])
    // The group is named for its container; what that is built from has a name of its own.
    const own = all.filter((r) => r.kind === 'container')
    const main = own.find((r) => r.container === g.id) ?? own[0]
    return all.map((r) =>
      r === main
        ? pinOf(r, called(g.label), null, g.icon)
        : pinOf(r, called(r.container), g.label, g.icon),
    )
  })
  const rank = (p: Pin) => (p.behind ? (p.held ? 1 : 0) : 2)
  return pins.sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name))
}

/** The names of the pins that move with another one that is ready. */
export function carried(pins: readonly Pin[]): Set<string> {
  return new Set(pins.filter((p) => p.behind && !p.held).flatMap((p) => p.row.lockstep))
}

export function findsPin(p: Pin, q: string): boolean {
  const all = `${p.name} ${p.of ?? ''} ${p.row.container} ${p.row.image ?? ''}`.toLowerCase()
  return q
    .toLowerCase()
    .split(/\s+/)
    .every((w) => all.includes(w))
}

/** `12.4` and `12.4.0` are one. */
export const sameVersion = (a: string, b: string) => {
  const short = (v: string) => numberOf(v).replace(/(\.0)+$/, '')
  return short(a) === short(b)
}

/** A gap as it is read: the versions up to the chosen one, newest first, and the one that runs. */
export function readGap(
  gap: VersionGap,
  to: string | null,
): { ahead: ReleaseNote[]; mine: ReleaseNote | null } {
  const at = gap.installed
  const own = at === null ? -1 : gap.releases.findIndex((r) => sameVersion(r.version, at))
  const newer = own === -1 ? gap.releases : gap.releases.slice(0, own)
  const top = to === null ? -1 : newer.findIndex((r) => sameVersion(r.version, to))
  return { ahead: top > 0 ? newer.slice(top) : newer, mine: gap.releases[own] ?? null }
}

const BREAKS = /breaking|incompatib|before (you )?(upgrad|updat)|migration|action required/i
/** What an update can break, as its own notes say it. */
export const breaksOf = (ahead: readonly ReleaseNote[]): { version: string; says: string }[] =>
  ahead.flatMap((r) =>
    r.sections
      .filter((s) => BREAKS.test(s.name))
      .flatMap((s) => s.items.map((says) => ({ version: plain(r.version), says }))),
  )

const DAY = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short', timeZone: 'UTC' })
const YEAR = new Intl.DateTimeFormat('en-GB', {
  day: 'numeric',
  month: 'short',
  year: 'numeric',
  timeZone: 'UTC',
})
/** `2026-12-21` is "21 Dec", with its year when that is another one. */
export function dateOf(iso: string, now = new Date()): string {
  const at = new Date(iso.slice(0, 10))
  if (Number.isNaN(at.getTime())) return iso
  return (at.getUTCFullYear() === now.getFullYear() ? DAY : YEAR).format(at)
}

/** What a run does, step by step, in its order. */
export const STEPS: readonly (readonly [phases: readonly string[], says: string])[] = [
  [['validating', 'fetching'], 'Checking what to change'],
  [['resolving'], 'Finding the new version'],
  [['pulling'], 'Downloading it'],
  [['waiting'], 'Waiting for other work to end'],
  [['writing', 'committing'], 'Writing it down'],
  [['building'], 'Building the system'],
  [['snapshotting', 'switching'], 'Starting the new version'],
  [['verifying'], 'Checking that it answers'],
  [['pushing'], 'Saving the change on GitHub'],
]
export const stepAt = (phase: string): number => STEPS.findIndex(([p]) => p.includes(phase))
