import { Link } from '@tanstack/react-router'
import { buildDurationMs, isOpenBuild } from '../../lib/build-display'
import { ms, num } from '../../lib/format'
import type { AppTabData } from '../../lib/operation-types'
import { Ago } from '../ago'
import { NoRows } from '../home/rows'
import { DETAIL_ROW, Detail, DetailRow, Details } from '../service/detail'
import { useCopies, useHealth } from '../service/health'
import { appTo } from '../shell/open'
import { Chip, Dot, Spark } from '../viz'
import { buildDot, buildSays, liveBuild, useBuilds } from './build-words'
import { DetectionLine } from './builds'
import { CommitTitle } from './commit-title'
import type { AppRecord, LoaderData } from './shared'

type Data = Extract<AppTabData, { kind: 'overview' }>
type Frame = NonNullable<LoaderData>

/** An app's first page: its last changes, how it does, what it uses this minute, and how it is built. */
export function Overview({ frame, d }: { frame: Frame; d: Data }) {
  const { app } = frame
  // `notes` is what the registry holds, whatever its shape: a mangled one shows as text.
  const notes = Object.entries((app.notes ?? {}) as Record<string, unknown>).map(
    ([k, v]): [string, string] => [k, typeof v === 'string' ? v : JSON.stringify(v)],
  )
  return (
    <Details>
      {app.sourceMode !== 'local' && <Changed app={app} />}
      <How app={app} status={frame.status} logs1h={d.logs1h} />
      <Uses r={d.resources} status={frame.status} />
      {d.build !== null && (
        <Detail title="Built with">
          <div className="py-2.5">
            <DetectionLine app={app.name} build={d.build} />
          </div>
        </Detail>
      )}
      {notes.length > 0 && (
        <Detail title="Why it is like this">
          {notes.map(([k, v]) => (
            <div key={k} className="border-border border-t py-2.5 first:border-t-0">
              <h3 className="m-0 font-semibold text-body">{k}</h3>
              <p className="mt-0.5 mb-0 max-w-[44rem] text-muted-foreground text-ui">{v}</p>
            </div>
          ))}
        </Detail>
      )}
    </Details>
  )
}

function Changed({ app }: { app: AppRecord }) {
  const { value } = useBuilds(app.name)
  const live = value === null ? undefined : liveBuild(value)
  return (
    <Detail title="What changed" to={appTo(app.name, 'deployments')} all="Every build">
      {value === null ? (
        <NoRows failed={false} />
      ) : value.length === 0 ? (
        <DetailRow k="Nothing was built yet">{null}</DetailRow>
      ) : (
        value.slice(0, 3).map((b) => {
          const took = isOpenBuild(b.state) ? null : buildDurationMs(b, 0)
          return (
            <Link
              key={b.id}
              to="/apps/$name/builds/$id"
              params={{ name: app.name, id: b.id }}
              className={`${DETAIL_ROW} text-foreground no-underline hover:underline`}
              title={took === null ? undefined : `Built in ${ms(took)}`}
            >
              <span className="flex min-w-0 items-center gap-2">
                <span className="truncate">
                  <CommitTitle app={app.name} sha={b.sha} />
                </span>
                {b === live && <Chip>Live</Chip>}
                {b.state !== 'succeeded' && (
                  <span className="inline-flex flex-none items-center gap-2 text-muted-foreground text-ui">
                    <Dot state={buildDot(b.state)} />
                    {buildSays(b.state)}
                  </span>
                )}
              </span>
              <span className="flex-none text-muted-foreground">
                <Ago at={b.createdAt} />
              </span>
            </Link>
          )
        })
      )}
    </Detail>
  )
}

function How({
  app,
  status,
  logs1h,
}: {
  app: AppRecord
  status: Frame['status']
  logs1h: number | null
}) {
  const health = useHealth({
    probe: app.stage === 'off' ? null : app.name,
    containers: [`app-${app.name}`],
  })
  const copies = useCopies().value?.services.find(
    (c) => c.owner.kind === 'app' && c.owner.id === app.name,
  )
  const answers = (health.value?.hours.answers ?? []).filter((n) => n !== null)
  const last = answers.at(-1)
  return (
    <Detail title="Health" to={appTo(app.name, 'health')} all="All of it">
      <DetailRow
        k={
          <span className="inline-flex items-center gap-2.5">
            <Dot
              state={status?.healthy === false || status?.containerUp === false ? 'bad' : 'ok'}
            />
            {status?.containerUp === false
              ? 'Stopped'
              : status?.healthy === false
                ? 'Not answering'
                : status?.healthy === true
                  ? 'Running'
                  : 'Running, nobody asks it whether it is up'}
          </span>
        }
      >
        {health.value?.says ?? ''}
      </DetailRow>
      {copies !== undefined && (
        <DetailRow k="Last copy">
          {copies.lastAt === null ? copies.says : <Ago at={copies.lastAt * 1000} />}
        </DetailRow>
      )}
      {last !== undefined && (
        <DetailRow k="Answers in">
          <span className="inline-flex items-baseline gap-3 [&>svg]:self-center">
            <Spark values={answers} tone="muted" width={120} height={20} />
            {ms(last)}
          </span>
        </DetailRow>
      )}
      <Link
        {...appTo(app.name, 'logs')}
        activeProps={{}}
        className={`${DETAIL_ROW} text-foreground no-underline hover:underline`}
      >
        <span>Lines in its log this hour</span>
        <span className="text-muted-foreground tabular-nums">{num(logs1h)}</span>
      </Link>
    </Detail>
  )
}

const mb = (n: number) => `${num(Math.round(n / (1024 * 1024)))} MB`
const of = (used: string, limit: string | null) => (limit === null ? used : `${used} of ${limit}`)

/** What it uses, and how much it may. */
function Uses({ r, status }: { r: Data['resources']; status: Frame['status'] }) {
  const killed = r.oomKills ?? 0
  return (
    <Detail title="Uses now">
      <DetailRow k="Requests">
        <Reading spark={status?.spark ?? []}>
          {status?.rpm == null ? 'Not known' : `${status.rpm.toFixed(1)} a minute`}
        </Reading>
      </DetailRow>
      <DetailRow k="Processor">
        <Reading spark={r.cpu.spark}>
          {r.cpu.used === null
            ? 'Not known'
            : of(
                `${r.cpu.used.toFixed(2)}${r.cpu.limit === null ? ' cores' : ''}`,
                r.cpu.limit === null ? null : `${String(r.cpu.limit)} cores`,
              )}
        </Reading>
      </DetailRow>
      <DetailRow
        k="Memory"
        title="Files it has read count too, so an app that works with files sits at its limit and is fine."
      >
        <Reading spark={r.memory.spark}>
          {r.memory.used === null
            ? 'Not known'
            : of(mb(r.memory.used), r.memory.limit === null ? null : mb(r.memory.limit))}
        </Reading>
      </DetailRow>
      <DetailRow k="Processes">
        {r.pids.used === null
          ? 'Not known'
          : of(String(r.pids.used), r.pids.limit === null ? null : String(r.pids.limit))}
      </DetailRow>
      {killed > 0 && (
        <DetailRow k="Stopped for using too much memory">
          <span className="font-semibold text-danger-ink">
            {killed === 1 ? 'Once' : `${String(killed)} times`}
          </span>
        </DetailRow>
      )}
    </Detail>
  )
}

function Reading({ spark, children }: { spark: number[]; children: string }) {
  return (
    <span className="inline-flex items-baseline gap-3 [&>svg]:self-center">
      <Spark values={spark} tone="muted" width={120} height={20} />
      {children}
    </span>
  )
}
