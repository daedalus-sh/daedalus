import { bytes, DASH } from '../../lib/format'
import type { AppTabData } from '../../lib/operation-types'
import { Bytes } from '../controls'
import { CAPTION, FOOT } from '../tokens'
import { BarList, Board, BoardGrid, Facts, Stat, StatStrip } from '../viz'
import { type AppRecord, LEDE } from './shared'

/**
 * The app's database on the shared cluster.
 *
 * Read entirely from postgres_exporter, and that is a boundary rather than a
 * shortcut: each app's role can reach its own database and nothing else, so
 * daedalus — which holds credentials for `daedalus` — genuinely cannot connect
 * to anything here. The exporter connects as a stats-only `monitoring` role
 * (pg_monitor, no table data) and publishes per-database counters for all
 * of them.
 *
 * So this page shows size, traffic and pressure, and never schema. A table
 * list would mean handing the control plane a connection to every app's data,
 * which is a real boundary traded for a nicer panel.
 */
export function Database({
  app,
  data,
}: {
  app: AppRecord
  data: Extract<AppTabData, { kind: 'database' }>['database']
}) {
  if (!app.postgres) {
    return (
      <p className={LEDE}>
        This app has no database. Turning on Postgres in Settings creates a role and a database on
        the shared cluster and injects <code>DATABASE_URL</code>; nothing else changes.
      </p>
    )
  }

  return (
    <>
      <StatStrip>
        <Stat
          label="Size on disk"
          value={<Bytes value={data.sizeBytes} />}
          spark={data.sizeTrend}
          sub="Last 30 days"
        />
        <Stat
          label="Connections"
          value={data.connections === null ? DASH : String(data.connections)}
          unit={data.maxConnections === null ? '' : `of ${String(data.maxConnections)}`}
          // -1 is postgres's own encoding for "no per-database cap", which is
          // the state every app here is in.
          sub={
            data.connectionLimit === null || data.connectionLimit < 0
              ? 'Shared by every app'
              : `At most ${String(data.connectionLimit)}`
          }
        />
        <Stat
          label="Cache hit"
          value={data.cacheHitPct === null ? DASH : `${tidy(data.cacheHitPct)}%`}
          // An idle database reads nothing, so there is no ratio to report —
          // a different statement from "0% of reads were cached".
          sub={data.cacheHitPct === null ? 'No reads in 10 minutes' : 'Read from memory'}
        />
        <Stat
          label="Transactions"
          value={data.commitsPerSec === null ? DASH : tidy(data.commitsPerSec)}
          unit="a second"
          tone={data.rollbackPct !== null && data.rollbackPct > 5 ? 'bad' : undefined}
          sub={data.rollbackPct === null ? 'Idle' : `${tidy(data.rollbackPct)}% undone`}
          title={
            data.rollbackPct !== null && data.rollbackPct > 5
              ? 'A high rollback share means the app is erroring, not the database.'
              : undefined
          }
        />
        <Stat
          label="Deadlocks"
          value={data.deadlocks === null ? DASH : data.deadlocks.toLocaleString('en-US')}
          tone={data.deadlocks !== null && data.deadlocks > 0 ? 'bad' : undefined}
          sub="Since the last start"
        />
        <Stat
          label="Spilled to disk"
          value={<Bytes value={data.tempBytes} />}
          sub="Queries too big for memory"
        />
      </StatStrip>

      <BoardGrid>
        <Board title="Connection" span={4}>
          <Facts
            list
            rows={[
              { k: 'Server', v: 'The shared Postgres' },
              { k: 'Database', v: <code>{app.name}</code> },
              { k: 'User', v: <code>{app.name}</code> },
              { k: 'Address', v: <code>pg:5432</code> },
              { k: 'The app reads it from', v: <code>DATABASE_URL</code> },
            ]}
          />
          <p className={FOOT}>
            The password is made here and never enters git. Rotate it by deleting{' '}
            <code>stacks/app-db/secrets/{app.name}/env</code> and rebuilding.
          </p>
          <p className={FOOT}>
            Everything on this tab comes from <code>postgres_exporter</code> on the shared cluster.
            There is no table list or query log because daedalus has no connection to this database:
            its own role can only reach <code>daedalus</code>, and that separation is worth more
            than the panel would be.
          </p>
        </Board>

        <Board title="Rows per second" span={4}>
          <Facts
            list
            rows={[
              { k: 'Read', v: fmtRate(data.tuples.fetched) },
              { k: 'Added', v: fmtRate(data.tuples.inserted) },
              { k: 'Changed', v: fmtRate(data.tuples.updated) },
              { k: 'Deleted', v: fmtRate(data.tuples.deleted) },
            ]}
          />
          <p className={CAPTION}>The average of the last 10 minutes.</p>
        </Board>

        <Board title="Beside the others" span={12}>
          <BarList
            items={data.cluster.map((c) => ({
              label: c.label,
              value: c.value,
              display: bytes(c.value),
              tone: c.label === app.name ? ('accent' as const) : ('muted' as const),
            }))}
            empty="No database answers."
          />
          <p className={FOOT}>
            Every database on the shared cluster by size, this one highlighted.
          </p>
        </Board>
      </BoardGrid>
    </>
  )
}

/** As many digits as say something: 100, 3.2, 0.08. */
const tidy = (v: number): string =>
  v.toLocaleString('en-US', { maximumFractionDigits: v < 1 ? 2 : 1 })
const fmtRate = (v: number | null): string => (v === null ? DASH : tidy(v))
