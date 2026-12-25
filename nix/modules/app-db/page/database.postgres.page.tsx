import { useCut } from '@daedalus/ui/components/cut'
import { TWO } from '@daedalus/ui/components/figure'
import { Face } from '@daedalus/ui/components/home/rows'
import { LogBoard } from '@daedalus/ui/components/logs'
import { PageState } from '@daedalus/ui/components/parts'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { useAddress } from '@daedalus/ui/components/server/addresses'
import { compareOf, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import {
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW,
} from '@daedalus/ui/components/table'
import { Dot, Facts, Section } from '@daedalus/ui/components/viz'
import { called, calledOf } from '@daedalus/ui/lib/called'
import { cn } from '@daedalus/ui/lib/cn'
import { bytes, DASH, duration, num, pct } from '@daedalus/ui/lib/format'
import type { DatabaseData } from '@daedalus/ui/modules/database/data'
import { Database } from 'lucide-react'

// Server › Storage › Databases: the database the apps share, and how each of them does in it.

type Postgres = Extract<DatabaseData, { tab: 'postgres' }>

function PostgresView({ d }: { d: Postgres }) {
  const worst = [...d.databases]
    .filter((x) => x.cacheHitPct !== null)
    .sort((a, b) => (a.cacheHitPct ?? 0) - (b.cacheHitPct ?? 0))[0]
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={d.up === null ? 'off' : d.up ? 'ok' : 'bad'} />
          {d.up === false
            ? 'Postgres does not answer'
            : `${num(d.databases.length)} databases, ${bytes(d.totals.sizeBytes)}`}
        </span>
      </PageState>
      <ServiceHead
        logo="/icon-postgres.svg"
        name="Postgres"
        version={d.gap.installed ?? d.version}
        versionNote="the shared database"
        verdict={verdictOf(d.gap)}
        compare={compareOf(d.gap, 'as it says itself')}
        lede="The database your apps share"
      />
      <Databases rows={d.databases} />
      <div className={cn(TWO, 'mt-11')}>
        <Section title="Right now">
          <Facts
            list
            rows={[
              {
                k: 'Connections',
                v: `${num(d.totals.connections)} of ${num(d.totals.maxConnections)}`,
              },
              { k: 'Locks held', v: num(d.totals.locks) },
              { k: 'Longest change still open', v: duration(d.totals.longestTxSeconds) },
            ]}
          />
          <p className="explain">
            A change that stays open for hours is stuck, and may hold a lock another app waits for.
          </p>
        </Section>
        <Section title="How well it does">
          <Facts
            list
            rows={[
              {
                k: 'Least often from memory',
                v:
                  worst === undefined
                    ? DASH
                    : `${called(worst.name.replaceAll('_', '-'))}, ${pct(worst.cacheHitPct, 2)}`,
              },
              { k: 'Did not fit in memory', v: bytes(d.totals.tempBytes) },
            ]}
          />
          <p className="explain">
            Under 95% from memory, a database is read from the disk too often. What did not fit in
            memory was written to the disk to sort or join it. Neither is a fault.
          </p>
        </Section>
      </div>
      <Changelog
        gap={d.gap}
        foot={
          <p className="explain">
            From postgresql.org, and only for the version that runs: a new major version means that
            every app stops for a while. Small versions repair faults and holes, and each one
            restarts every app that has a database here.
          </p>
        }
      />
      {d.mcp !== null && (
        <Changelog
          gap={d.mcp.gap}
          title="What changed, Claude"
          foot={
            <p className="explain">
              postgres-mcp signs in as claude_ro, who can read every database but the private ones,
              and can write to none.
            </p>
          }
        />
      )}
      <LogBoard
        source={{ stack: 'app-db' }}
        title="What Postgres wrote"
        neighbours={[
          {
            source: { unit: 'app-db-bootstrap.service' },
            label: 'Setting up a database',
            role: 'makes the database and the key of an app',
            note: 'Materialises one role, one database and one env file per fleet.appDatabases entry, generating the password on the home computer rather than in the store. An app that suddenly cannot connect after being declared is usually this not having run. Every tenant is ordered after it, and after podman-pg itself, so a mass restart re-queues them.',
          },
          ...(d.mcp === null
            ? []
            : [
                {
                  source: { container: 'mcp-app-db' },
                  label: 'Reading with Claude',
                  role: 'lets Claude read, and never write',
                  note: 'postgres-mcp in restricted mode, behind the LLM gateway, which hands it to one virtual key. A connection error here is usually the claude_ro role or its password, which the unit beside it converges.',
                },
                {
                  source: { unit: 'app-db-mcp-dsn.service' },
                  label: 'Its connection',
                  role: 'gives it the address and the key',
                  note: 'Renders the connection string from the password the role unit minted, before the tool server starts. A tool server that cannot sign in after a rotation needs a restart: this runs again first.',
                },
                {
                  source: { unit: 'app-db-claude-ro.service' },
                  label: 'Read-only role',
                  role: 'says what it may read',
                  note: 'Mints the role’s password on the home computer the first time, then grants read on everything and CONNECT on every database but a private app’s. A database created since its last run is not readable until it runs again.',
                },
              ]),
        ]}
      />
    </>
  )
}

const GRID = cn(
  'grid items-center gap-x-4',
  'grid-cols-[minmax(0,1fr)_6rem_6.5rem_6rem_4.5rem]',
  '@max-[40rem]/table:grid-cols-[minmax(0,1fr)_auto]',
)
const MID = '@max-[40rem]/table:hidden'
/** Under this a database is read from the disk too often. */
const CACHE_FLOOR = 95
/** Above this share of changes taken back, an app tries again or fails. */
const ROLLBACK_CEILING = 5

function Databases({ rows }: { rows: Postgres['databases'] }) {
  const { shown, more } = useCut(rows, 12)
  const who = useAddress()
  return (
    <Section title="Databases">
      <ul className={TABLE} aria-label="Databases">
        <li aria-hidden="true" className={cn(GRID, TABLE_HEAD)}>
          <span>Of</span>
          <span className={cn(MID, 'text-right')}>Connections</span>
          <span className={cn(MID, 'text-right')}>From memory</span>
          <span className={cn(MID, 'text-right')}>Taken back</span>
          <span className="text-right">Size</span>
        </li>
        {rows.length === 0 && <li className={TABLE_EMPTY}>No database was seen</li>}
        {shown.map((db) => {
          const dashed = db.name.replaceAll('_', '-')
          const { owner } = who(dashed)
          const all = (db.commits ?? 0) + (db.rollbacks ?? 0)
          const share = db.rollbacks === null || all === 0 ? 0 : (db.rollbacks / all) * 100
          const low = db.cacheHitPct !== null && db.cacheHitPct < CACHE_FLOOR
          const often = share > ROLLBACK_CEILING
          const dead = db.deadlocks ?? 0
          const back =
            dead > 0
              ? `${num(dead)} deadlocks`
              : `${num(db.rollbacks)}${often ? `, ${pct(share, 0)}` : ''}`
          return (
            <li key={db.name} className={cn(GRID, TABLE_ROW)}>
              <span className="flex min-w-0 items-center gap-3">
                <Face owner={owner} icon={Database} size={26} />
                <span className="min-w-0">
                  <span className={cn(CELL_NAME, 'block')} title={db.name}>
                    {calledOf(dashed, owner)}
                  </span>
                  <span className={cn(CELL_SUB, 'hidden @max-[40rem]/table:block')}>
                    {`${num(db.connections)} connected, ${pct(db.cacheHitPct, 1)} from memory`}
                    {(dead > 0 || often) && `, ${back} taken back`}
                  </span>
                </span>
              </span>
              <span className={cn(CELL_QUIET, MID, 'text-right')}>{num(db.connections)}</span>
              <span className={cn(CELL_QUIET, MID, 'inline-flex items-center justify-end gap-2')}>
                {low && <Dot state="warn" />}
                {pct(db.cacheHitPct, 1)}
              </span>
              <span className={cn(CELL_QUIET, MID, 'inline-flex items-center justify-end gap-2')}>
                {(dead > 0 || often) && <Dot state="warn" />}
                {back}
              </span>
              <span className="text-right text-foreground text-ui tabular-nums">
                {bytes(db.sizeBytes)}
              </span>
            </li>
          )
        })}
      </ul>
      {more}
      <p className="explain">
        An app that takes back many of its changes tries again and again, or fails. A database whose
        app is gone stays until someone deletes it.
      </p>
    </Section>
  )
}

export default function PostgresPage({ data }: { data: Postgres }) {
  return <PostgresView d={data} />
}
