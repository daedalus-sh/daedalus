import { Link } from '@tanstack/react-router'
import type { Owner, Run, ServiceCopies } from '../../host/controller/generated'
import { called } from '../../lib/called'
import { bytes, ms } from '../../lib/format'
import { whatOf, whenOf } from '../../lib/home'
import { groupLogs, LEVELS } from '../../lib/log-format'
import { sayOf } from '../../lib/log-lines'
import type { LogSource } from '../../lib/log-source'
import { type ModuleWeb, webPublicAfter } from '../../lib/module-switch'
import type { Service } from '../../lib/services'
import { numberOf, shortOf } from '../../lib/updates'
import type { UpdatesData } from '../../modules/system/data/updates'
import { Ago } from '../ago'
import { NoRows } from '../home/rows'
import { useLines } from '../log/read'
import { useNow } from '../poll'
import { serviceTo } from '../shell/open'
import { useWait } from '../together'
import { Chip, Dot, type DotState } from '../viz'
import { ownPart, useLong, versionsOf } from './changed'
import { DETAIL_ROW, Detail, DetailRow, Details, Reading } from './detail'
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
  state: { dot: DotState; says: string } | null | undefined
  runs: readonly Run[] | null
  copies: ServiceCopies | null
  web: readonly ModuleWeb[]
  updates: UpdatesData | null
}) {
  const logs = s.logs ?? runs?.find((r) => r.container !== null && r.logs !== null)?.logs ?? null
  return (
    <div className="mt-11 first:mt-0 [div:empty+&]:mt-0">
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
  useWait(updates === null)
  const now = useNow(false) ?? Date.now()
  const versions = updates === null ? [] : versionsOf(updates, containers).slice(0, 3)
  const past = value?.events.flatMap((e) => ownPart(e, owner, s.runs ?? null) ?? []).slice(0, 2)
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
            <span className="flex min-w-0 items-center gap-2.5 max-rail:flex-wrap max-rail:gap-y-0">
              <b className="truncate font-semibold tabular-nums">
                {onBase
                  ? `Built on ${base} ${numberOf(r.tag ?? '')}`
                  : shortOf(r.running.version ?? r.tag ?? 'No number')}
              </b>
              {!onBase && (
                <Chip className={versions.length > 1 ? 'max-rail:hidden' : undefined}>Running</Chip>
              )}
              {versions.length > 1 && (
                <span className="truncate text-muted-foreground">{called(r.container)}</span>
              )}
            </span>
            <span className="flex-none text-muted-foreground tabular-nums">
              {newer
                ? next == null
                  ? 'A newer one is ready'
                  : `${shortOf(next)} is ready`
                : r.verdict === 'current'
                  ? 'The newest'
                  : ''}
            </span>
          </Link>
        )
      })}
      {past?.map((e) => (
        <DetailRow key={`${e.kind} ${String(e.at)} ${e.id ?? ''}`} k={whatOf(e)}>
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
  state: { dot: DotState; says: string } | null | undefined
  copies: ServiceCopies | null
}) {
  const { value } = useHealth(asked)
  const line = (k: 'answers' | 'memory') => (value?.hours[k] ?? []).filter((n) => n !== null)
  const answers = line('answers')
  const memory = line('memory')
  // What nothing measures has nothing to say here; its Health has the rest.
  if (state == null && copies === null && answers.length === 0 && memory.length === 0) return null
  return (
    <Detail title="Health" to={serviceTo(s.id, 'health')} all="All of it">
      {state != null && (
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
          {copies.lastAt === null ? (
            <span title={copies.says}>Not copied</span>
          ) : (
            <Ago at={copies.lastAt * 1000} />
          )}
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

const clock = new Intl.DateTimeFormat('en-GB', { timeStyle: 'medium' })

/** The last five lines it wrote, read once. */
function LastLines({ source }: { source: LogSource }) {
  const { lines, state } = useLines({ source, window: '24h', filter: '' }, false)
  if (state === 'reading') return <div aria-hidden="true" className="h-[148px]" />
  if (state === 'failed') return <NoRows failed />
  if (state === 'unlisted')
    return <p className="m-0 py-2.5 text-muted-foreground">It cannot be read from here.</p>
  const rows = groupLogs(lines).slice(-5)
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
          <span className="min-w-0 truncate">{sayOf(r)}</span>
        </li>
      ))}
    </ol>
  )
}
