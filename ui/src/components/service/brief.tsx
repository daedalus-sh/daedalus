import { Link } from '@tanstack/react-router'
import { useEffect, useState } from 'react'
import type { Owner, Run, ServiceCopies } from '../../host/controller/generated'
import { bytes, ms } from '../../lib/format'
import { lineOf, whenOf } from '../../lib/home'
import type { LogSource } from '../../lib/log-source'
import { type ModuleWeb, webPublicAfter } from '../../lib/module-switch'
import type { Service } from '../../lib/services'
import type { UpdatesData } from '../../modules/system/data/updates'
import { Ago } from '../ago'
import { NoRows } from '../home/rows'
import { readPages } from '../log-viewer'
import { groupLogs, LEVELS, type Row } from '../log-viewer-format'
import { useNow } from '../poll'
import { serviceTo } from '../shell/open'
import { Chip, Dot, type DotState, Spark } from '../viz'
import { owned, useLong, versionsOf } from './changed'
import { DETAIL_ROW, Detail, DetailRow, Details } from './detail'
import { type Asked, useHealth } from './health'

/** The end of a service's first page: a few lines of each of its other pages, and the way to them. */
export function Brief({
  s,
  owner,
  asked,
  state,
  runs,
  copies,
  web,
  updates,
}: {
  s: Service
  owner: Owner
  asked: Asked
  state: { dot: DotState; says: string } | null
  runs: readonly Run[] | null
  copies: ServiceCopies | null
  web: readonly ModuleWeb[]
  updates: UpdatesData | null
}) {
  const logs = s.logs ?? runs?.find((r) => r.container !== null && r.logs !== null)?.logs ?? null
  return (
    <div className="mt-11">
      <Details>
        <Changed s={s} owner={owner} containers={asked.containers} updates={updates} />
        <How s={s} asked={asked} state={state} copies={copies} />
        {logs !== null && (
          <Detail title="Logs" to={serviceTo(s.id, 'logs')} all="All logs">
            <LastLines key={JSON.stringify(logs)} source={logs} />
          </Detail>
        )}
        {web.length > 0 && (
          <Detail title="Settings" to={serviceTo(s.id, 'settings')} all="All settings">
            {web.map((w) => (
              <DetailRow key={w.name} k={web.length === 1 ? 'Address' : w.label}>
                {w.hostname}
              </DetailRow>
            ))}
            <DetailRow k="Who can open it">
              {web.some(webPublicAfter) ? 'Anyone with the address' : 'At home only'}
            </DetailRow>
          </Detail>
        )}
      </Details>
    </div>
  )
}

function Changed({
  s,
  owner,
  containers,
  updates,
}: {
  s: Service
  owner: Owner
  containers: readonly string[]
  updates: UpdatesData | null
}) {
  const { value, failed } = useLong()
  const now = useNow(false) ?? Date.now()
  const versions = updates === null ? [] : versionsOf(updates, containers).slice(0, 3)
  const past = value?.events.filter((e) => owned(e, owner, s.runs ?? null)).slice(0, 2)
  if (updates !== null && versions.length === 0 && past?.length === 0) return null
  const to = serviceTo(s.id, 'changed')
  return (
    <Detail title="What changed" to={to} all="Versions and notes">
      {updates === null && past === undefined && <NoRows failed={failed} n={2} />}
      {versions.map((r) => {
        const newer = r.verdict === 'newer-tag' || r.verdict === 'tag-moved'
        const next = r.verdict === 'newer-tag' ? r.freshness?.newerTag : r.freshness?.remoteVersion
        // What the server builds itself has the number of what it is built on.
        const base = r.image?.split('/').at(-1)?.split(':')[0] ?? ''
        const onBase = r.running.version === null && base !== '' && !containers.includes(base)
        return (
          <Link
            key={r.container}
            {...to}
            activeProps={{}}
            className={`${DETAIL_ROW} text-foreground no-underline hover:underline`}
          >
            <span className="flex min-w-0 items-center gap-2.5">
              <b className="truncate font-semibold tabular-nums">
                {onBase ? `Built on ${base} ${r.tag}` : (r.running.version ?? r.tag ?? 'No number')}
              </b>
              {!onBase && (
                <Chip className={versions.length > 1 ? 'max-rail:hidden' : undefined}>Running</Chip>
              )}
              {versions.length > 1 && (
                <span className="truncate text-muted-foreground">{r.container}</span>
              )}
            </span>
            <span className="flex-none text-muted-foreground tabular-nums">
              {newer
                ? next == null
                  ? 'A newer one is ready'
                  : `${next} is ready`
                : r.verdict === 'current'
                  ? 'The newest'
                  : ''}
            </span>
          </Link>
        )
      })}
      {past?.map((e) => (
        <DetailRow key={`${e.kind} ${String(e.at)} ${e.id ?? ''}`} k={lineOf(e).what}>
          {whenOf(e.at, now)}
        </DetailRow>
      ))}
    </Detail>
  )
}

function How({
  s,
  asked,
  state,
  copies,
}: {
  s: Service
  asked: Asked
  state: { dot: DotState; says: string } | null
  copies: ServiceCopies | null
}) {
  const { value } = useHealth(asked)
  const line = (k: 'answers' | 'memory') => (value?.hours[k] ?? []).filter((n) => n !== null)
  const answers = line('answers')
  const memory = line('memory')
  return (
    <Detail title="Health" to={serviceTo(s.id, 'health')} all="All of it">
      {state !== null && (
        <DetailRow
          k={
            <span className="inline-flex items-center gap-2.5">
              <Dot state={state.dot} />
              {state.says}
            </span>
          }
        >
          {asked.probe === null ? '' : (value?.says ?? '')}
        </DetailRow>
      )}
      {copies !== null && (
        <DetailRow k="Last copy">
          {copies.lastAt === null ? copies.says : <Ago at={copies.lastAt * 1000} />}
        </DetailRow>
      )}
      {answers.length > 0 && (
        <DetailRow k="Answers in">
          <Reading line={answers}>{ms(answers.at(-1) ?? 0)}</Reading>
        </DetailRow>
      )}
      {memory.length > 0 && (
        <DetailRow k="Memory">
          <Reading line={memory}>{bytes(memory.at(-1) ?? 0)}</Reading>
        </DetailRow>
      )}
    </Detail>
  )
}

const Reading = ({ line, children }: { line: number[]; children: string }) => (
  <span className="inline-flex items-center gap-3">
    <span className="flex self-center">
      <Spark values={line} tone="muted" width={120} height={20} />
    </span>
    {children}
  </span>
)

const clock = new Intl.DateTimeFormat('en-GB', { timeStyle: 'medium' })

/** The last five lines it wrote, read once. */
function LastLines({ source }: { source: LogSource }) {
  const [rows, setRows] = useState<Row[] | 'failed' | null>(null)
  useEffect(() => {
    const abort = new AbortController()
    void (async () => {
      const res = await fetch('/api/log-viewer', {
        method: 'POST',
        mode: 'same-origin',
        cache: 'no-store',
        headers: { 'content-type': 'application/json' },
        signal: abort.signal,
        body: JSON.stringify({ source, window: 'now-24h', filter: '', live: false }),
      })
      if (!res.ok || res.body === null) throw new Error('Unavailable')
      let n = 0
      await readPages(res.body, (entries) =>
        setRows(groupLogs(entries.map((e) => ({ ...e, id: ++n }))).slice(-5)),
      )
    })().catch(() => {
      if (!abort.signal.aborted) setRows('failed')
    })
    return () => abort.abort()
  }, [source])
  if (rows === null) return <div aria-hidden="true" className="h-[148px]" />
  if (rows === 'failed') return <NoRows failed />
  if (rows.length === 0)
    return <p className="m-0 py-2.5 text-muted-foreground">Nothing in 24 hours.</p>
  return (
    <ol className="m-0 list-none p-0 py-1 font-mono text-note">
      {rows.map((r) => (
        <li key={r.id} className="flex h-7 min-w-0 items-center gap-2.5">
          <time className="flex-none text-muted-foreground tabular-nums">
            {clock.format(Number(BigInt(r.atNs) / 1000000n))}
          </time>
          <span
            title={LEVELS[r.level].label}
            className={`size-1.5 flex-none rounded-full ${LEVELS[r.level].dot}`}
          />
          <span className="min-w-0 truncate">
            {r.fields.find(([k]) => /^(message|msg)$/i.test(k))?.[1] ?? r.line}
          </span>
        </li>
      ))}
    </ol>
  )
}
