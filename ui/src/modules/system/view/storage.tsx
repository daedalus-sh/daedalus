import { Check, Database, FolderClosed, History, TriangleAlert } from 'lucide-react'
import { TWO } from '../../../components/figure'
import { Face, Row, Rows } from '../../../components/home/rows'
import { PageState } from '../../../components/parts'
import { useNow } from '../../../components/poll'
import { page } from '../../../components/server/overview'
import { useBackups, useDatabases, useDisks, useFiles } from '../../../components/server/reads'
import { Dot, Section } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import type { ZpoolFacts } from '../../../lib/dashboard/host-facts'
import { bytes, num } from '../../../lib/format'
import { dayOf, whenOf } from '../../../lib/home'
import { FULL, poolName } from '../../../lib/pools'
import type { SystemData } from '../data'

// Server › Storage, its first page: where everything is, where the copy goes, and what fills the disks.

export type Pools = Extract<SystemData, { tab: 'pools' }>
/** Older than this and the hourly copy is late. */
export const LATE = 2 * 3600

/** What a dataset holds, by the last part of its name. */
const HOLDS: Record<string, string> = {
  backup: 'Copy of the system disk',
  books: 'Books',
  'daedalus-builds': 'Builds',
  home: 'Your folders',
  immich: 'Photos',
  media: 'Films and shows',
  movies: 'Films',
  nix: 'Programs',
  photos: 'Photos',
  root: 'The system',
  selfhost: 'Apps and databases',
  shared: 'Shared files',
  tv: 'Films and shows',
}
export const holds = (dataset: string): string => {
  const last = dataset.split('/').pop() ?? dataset
  return HOLDS[last] ?? `${last.charAt(0).toUpperCase()}${last.slice(1).replace(/[-_]/g, ' ')}`
}

/** "Copy of your folders", but "Copy of Minecraft": a name keeps its capital. */
export const copyOf = (dataset: string): string => {
  const what = holds(dataset)
  const known = HOLDS[dataset.split('/').pop() ?? dataset] !== undefined
  return `Copy of ${known ? what.charAt(0).toLowerCase() + what.slice(1) : what}`
}

/** When every pair was last copied: the oldest of them. */
export function useCopied(): { at: number | null; late: boolean; any: boolean } {
  const now = useNow(true)
  const pairs = useBackups().value?.pairs ?? []
  const all = pairs.map((p) => p.targetAt).filter((x) => x !== null)
  const at = pairs.length > 0 && all.length === pairs.length ? Math.min(...all) : null
  return {
    at,
    any: pairs.length > 0,
    late: pairs.some((p) => (p.lagSeconds ?? LATE + 1) > LATE) && now !== null,
  }
}

export const agoOf = (at: number, now: number): string => {
  const min = Math.max(0, Math.round((now / 1000 - at) / 60))
  if (min < 90) return `${num(min)} min ago`
  const h = Math.round(min / 60)
  return h < 48 ? `${num(h)} hours ago` : `${num(Math.round(h / 24))} days ago`
}

export function StorageState({ d }: { d: Pools }) {
  const now = useNow(true)
  const copied = useCopied()
  const disks = useDisks().value?.disks ?? []
  const named = (p: ZpoolFacts) => poolName(p, d.datasets)
  const bad = [
    ...d.pools.filter((p) => p.health !== 'ONLINE').map((p) => `${named(p)} has a fault`),
    ...disks.filter((x) => x.passed === false).map((x) => `The disk ${x.device} is failing`),
  ]
  const warn = [
    ...d.pools.filter((p) => p.capacityPct > FULL).map((p) => `${named(p)} is nearly full`),
    ...(copied.late ? ['The copy is late'] : []),
  ]
  const says = bad[0] ?? warn[0] ?? 'Healthy'
  return (
    <PageState>
      <span className="inline-flex items-center gap-2">
        <Dot state={bad.length > 0 ? 'bad' : warn.length > 0 ? 'warn' : 'ok'} />
        {says}
        {copied.at !== null && now !== null && `, copied ${agoOf(copied.at, now)}`}
      </span>
    </PageState>
  )
}

/* ── what fills them ──────────────────────────────────────────────────── */

/** Five greys, the darkest for the largest. */
const SHADE = [
  'opacity-90',
  'opacity-70',
  'opacity-50',
  'opacity-35',
  'opacity-25',
  'opacity-15',
] as const

export function Fills({ d }: { d: Pools }) {
  return (
    <div className="flex flex-col gap-11">
      {d.pools.map((p) => {
        const own = d.datasets
          .filter((x) => x.name.startsWith(`${p.name}/`) && x.name.split('/').length === 2)
          .map((x) => ({ name: holds(x.name), bytes: x.usedBytes }))
          .sort((a, b) => b.bytes - a.bytes)
        const shown = own.slice(0, 5)
        const other = Math.max(0, p.allocBytes - shown.reduce((n, x) => n + x.bytes, 0))
        const parts =
          other > p.sizeBytes / 500 ? [...shown, { name: 'Other', bytes: other }] : shown
        const total = Math.max(
          p.sizeBytes,
          parts.reduce((n, x) => n + x.bytes, 0),
        )
        return (
          <Section key={p.name} title={`What fills the ${poolName(p, d.datasets).toLowerCase()}`}>
            <div
              className="flex h-7 gap-0.5 overflow-hidden rounded-lg bg-raised"
              aria-hidden="true"
            >
              {parts.map((x, i) => (
                <span
                  key={x.name}
                  title={`${x.name}: ${bytes(x.bytes)}`}
                  className={cn('block h-full min-w-px bg-foreground', SHADE[i])}
                  style={{ width: `${String((x.bytes / total) * 100)}%` }}
                />
              ))}
            </div>
            <ul className="m-0 mt-3 flex list-none flex-wrap gap-x-5 gap-y-2 p-0 text-ui tabular-nums">
              {[...parts, { name: 'Free', bytes: p.freeBytes }].map((x, i) => (
                <li key={x.name} className="flex items-center gap-2">
                  <span
                    aria-hidden="true"
                    className={cn(
                      'size-2.5 rounded-[3px]',
                      x.name === 'Free' ? 'bg-raised' : cn('bg-foreground', SHADE[i]),
                    )}
                  />
                  {x.name}
                  <span className="text-muted-foreground">{bytes(x.bytes)}</span>
                </li>
              ))}
            </ul>
          </Section>
        )
      })}
    </div>
  )
}

/* ── kept here, and lately ────────────────────────────────────────────── */

const total = (of: (number | null)[] | undefined): number | undefined =>
  of?.reduce<number>((n, x) => n + (x ?? 0), 0)

export function KeptAndLately({ d }: { d: Pools }) {
  const now = useNow(true)
  const databases = useDatabases().value?.databases
  const files = useFiles().value?.buckets?.filter((b) => (b.bytes ?? 0) > 0)
  const copied = useCopied()
  const backups = useBackups().value
  const disks = useDisks().value?.disks ?? []
  const checks = d.pools.map((p) => p.scrub).filter((s) => s !== null)
  const errors = checks.reduce((n, s) => n + (s.errors ?? 0), 0)
  const checked = Math.min(...checks.map((s) => s.endedAt ?? s.startedAt ?? 0))
  const tests = disks
    .map((x) => {
      const t = x.selfTests[0]
      return t?.hours == null || x.powerOnHours === null
        ? null
        : { passed: t.passed, ago: x.powerOnHours - t.hours }
    })
    .filter((x) => x !== null)
  const failed = tests.filter((t) => !t.passed).length
  const size = (n: number | undefined) => (n === undefined ? undefined : bytes(n))
  const done = (ok: boolean) => <Face icon={ok ? Check : TriangleAlert} />
  return (
    <div className={cn(TWO, 'mt-11')}>
      <Section title="Kept here">
        <Rows label="Kept here">
          <Row
            to={page('database', 'postgres')}
            face={<Face icon={Database} />}
            name="Databases"
            what={databases === undefined ? '' : `${num(databases.length)} of them`}
            value={size(total(databases?.map((x) => x.sizeBytes)))}
          />
          <Row
            to={page('database', 'garage')}
            face={<Face icon={FolderClosed} />}
            name="Files"
            what={files === undefined ? '' : `Of ${num(files.length)} of your apps`}
            value={size(total(files?.map((x) => x.bytes)))}
          />
          <Row
            to={page('system', 'backups')}
            face={<Face icon={History} />}
            name="Older moments"
            what={`${num(d.snapshots)} to go back to`}
            value={bytes(d.snapshotBytes)}
          />
        </Rows>
      </Section>
      <Section title="Lately">
        <Rows label="Lately">
          <Row
            to={page('system', 'backups')}
            face={done(copied.any && !copied.late)}
            name="Hourly copy"
            what={
              !copied.any
                ? 'Not set up'
                : copied.late
                  ? 'It is late'
                  : `${bytes(backups?.totalReplicatedBytes ?? null)} copied`
            }
            value={copied.at !== null && now !== null ? whenOf(copied.at, now) : undefined}
          />
          <Row
            to={page('system', 'pools')}
            face={done(checks.length > 0 && errors === 0)}
            name="Look for errors"
            what={
              checks.length === 0
                ? 'Never done'
                : errors === 0
                  ? 'None found'
                  : `${num(errors)} found`
            }
            value={checks.length > 0 && now !== null ? dayOf(checked, now) : undefined}
          />
          <Row
            to={page('system', 'disks')}
            face={done(tests.length > 0 && failed === 0)}
            name="Disk test"
            what={
              tests.length === 0
                ? 'Never done'
                : failed > 0
                  ? `${num(failed)} did not pass`
                  : tests.length === disks.length
                    ? 'Every disk passed'
                    : `${num(tests.length)} of ${num(disks.length)} passed`
            }
            value={
              tests.length > 0 && now !== null
                ? dayOf(now / 1000 - Math.max(...tests.map((t) => t.ago)) * 3600, now)
                : undefined
            }
          />
        </Rows>
      </Section>
    </div>
  )
}
