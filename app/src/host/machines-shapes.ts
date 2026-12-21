import { sql } from 'drizzle-orm'
import {
  type AnyPgColumn,
  bigint,
  boolean,
  check,
  index,
  integer,
  jsonb,
  pgTable,
  primaryKey,
  real,
  text,
  timestamp,
  uniqueIndex,
} from 'drizzle-orm/pg-core'
import type { KeptDeviceFacts } from '../lib/agent/light'
import {
  NODE_STATES,
  type NodePolicy,
  type NodeState,
  RUNNER_JOB_STATUSES,
  RUNNER_STATES,
  type RunnerJobStatus,
  type RunnerState,
} from './schema'

// Wave 6.3.6: the shapes of the ten tables of the machines that Postgres no
// longer holds (`nodes`, the seven game tables, the two runner tables). The
// controller's store is their only copy; the app reads them through
// `machines.rows` and writes them through `machines.write`
// (host/machines-door.ts), each row the image the table had (`to_jsonb`:
// Postgres column names, timestamps as text). These definitions are how an
// image becomes the row Drizzle would have read (host/machines-rows.ts
// `fromImage`, by each table's own columns) and the row types the code
// names. They are NOT the migration schema (drizzle.config.ts reads
// host/schema.ts alone, so drizzle-kit dropped the tables): never query
// them, nothing in the database answers to these names.

const oneOf = (column: AnyPgColumn, values: readonly string[]) =>
  sql`${column} IN (${sql.raw(values.map((v) => `'${v}'`).join(', '))})`

export const nodes = pgTable(
  'nodes',
  {
    id: text('id').primaryKey(),
    publicKey: text('public_key').notNull().unique(),
    state: text('state').$type<NodeState>().notNull(),
    hostname: text('hostname').notNull(),
    os: text('os').notNull(),
    arch: text('arch').notNull(),
    agentVersion: text('agent_version').notNull(),
    mac: text('mac'),
    lanIp: text('lan_ip'),
    firstSeenAt: timestamp('first_seen_at', { withTimezone: true }).notNull().defaultNow(),
    lastSeenAt: timestamp('last_seen_at', { withTimezone: true }).notNull().defaultNow(),
    approvedAt: timestamp('approved_at', { withTimezone: true }),
    approvedBy: text('approved_by'),
    revokedAt: timestamp('revoked_at', { withTimezone: true }),
    /// What the box wants of this machine, set on Settings › Machines and
    /// handed to the controller in the desired set. A JSON object rather than
    /// columns because it holds the agent's vocabulary (agent/src/api/wire.rs
    /// `DesiredPolicy`, cut down by lib/agent/policy.ts) beside the box's own; absent
    /// keys mean the agent's own defaults. Postgres, not site/: nothing nix
    /// builds reads it, so changing it is an UPDATE and nothing rebuilds.
    policy: jsonb('policy').$type<NodePolicy>().notNull().default({}),
    /// Who changed the policy last — an admin's label from a page, or
    /// `node:<id>` when the machine asked from its menu bar or santree — and
    /// when: the Machines card's "Last changed by" line.
    policyChangedBy: text('policy_changed_by'),
    policyChangedAt: timestamp('policy_changed_at', { withTimezone: true }),
    /// What a phone or tablet last said it is (lib/agent/light.ts): kept
    /// because such a node is connected only while its app is open, and the
    /// controller forgets it on a restart. Null for every other machine.
    device: jsonb('device').$type<KeptDeviceFacts>(),
  },
  (t) => [check('nodes_state_check', oneOf(t.state, NODE_STATES))],
)

// ── League of Legends (core/league/) ─────────────────────────────────────────
//
// What the machines' agents read from the League client and game
// (agent/src/node/league/), as the controller hands it over (`nodes.league`).
// Three tables, by how long each thing is worth keeping:
//
// - league_latest: the newest body of every key each machine pushed — the
//   client's state, each LCU endpoint, the live game — one row per key, so a
//   page shows the whole picture after a restart. Small, overwritten.
// - league_games: one row per game, its record kept for the last
//   `GAMES_KEPT` games (core/league/retention.ts): what champion select,
//   the live game and the end-of-game block said last, and the match
//   history's full record and timeline.
// - league_frames: every frame pushed during a game, in order, as a diff
//   against the one before of the same key (a full body every so often), so
//   any second of the game can be rebuilt — kept for the last
//   `FRAME_GAMES` games only.

export const leagueLatest = pgTable(
  'league_latest',
  {
    nodeId: text('node_id').notNull(),
    kind: text('kind').notNull(),
    key: text('key').notNull(),
    seq: bigint('seq', { mode: 'number' }).notNull(),
    at: timestamp('at', { withTimezone: true }).notNull(),
    body: jsonb('body'),
  },
  (t) => [uniqueIndex('league_latest_key').on(t.nodeId, t.kind, t.key)],
)

export const leagueGames = pgTable(
  'league_games',
  {
    gameId: bigint('game_id', { mode: 'number' }).primaryKey(),
    nodeId: text('node_id'),
    startedAt: timestamp('started_at', { withTimezone: true }),
    endedAt: timestamp('ended_at', { withTimezone: true }),
    updatedAt: timestamp('updated_at', { withTimezone: true }).notNull().defaultNow(),
    /** What the list shows, derived at ingest (core/league/summary.ts). */
    summary: jsonb('summary').$type<Record<string, unknown>>().notNull().default({}),
    champSelect: jsonb('champ_select'),
    session: jsonb('session'),
    live: jsonb('live'),
    eog: jsonb('eog'),
    detail: jsonb('detail'),
    timeline: jsonb('timeline'),
    frames: integer('frames').notNull().default(0),
  },
  (t) => [index('league_games_recent').on(t.startedAt)],
)

export const leagueFrames = pgTable(
  'league_frames',
  {
    gameId: bigint('game_id', { mode: 'number' })
      .notNull()
      .references(() => leagueGames.gameId, { onDelete: 'cascade' }),
    n: integer('n').notNull(),
    at: timestamp('at', { withTimezone: true }).notNull(),
    kind: text('kind').notNull(),
    key: text('key').notNull(),
    /** Seconds into the game, for `live` frames. */
    gameTime: real('game_time'),
    /** `body` is the whole body rather than a diff. */
    full: boolean('full').notNull(),
    body: jsonb('body'),
  },
  (t) => [
    uniqueIndex('league_frames_n').on(t.gameId, t.n),
    index('league_frames_key').on(t.gameId, t.kind, t.key),
  ],
)

// ── Age of Empires II (core/aoe/) ────────────────────────────────────────────
//
// What the machines' agents read from the game's recordings
// (agent/src/node/aoe/), as the controller hands it over (`nodes.aoe`).
//
// - aoe_clients: each machine's reader, as it last described itself (where
//   it looked, the recordings it found, the game being played).
// - aoe_games: one row per recorded game: the lobby (settings, players, map),
//   where the reading stands, and what the list shows.
// - aoe_ops: the game's operations in the batches the agent sent them, in
//   order (`first` is the first operation's number). Nothing is thinned: a
//   recording is rebuilt whole from its rows.

export const aoeClients = pgTable('aoe_clients', {
  nodeId: text('node_id').primaryKey(),
  at: timestamp('at', { withTimezone: true }).notNull(),
  body: jsonb('body'),
})

export const aoeGames = pgTable(
  'aoe_games',
  {
    /** The lobby's id, with the clock it starts at when restored from a save. */
    key: text('key').primaryKey(),
    nodeId: text('node_id'),
    startedAt: timestamp('started_at', { withTimezone: true }),
    endedAt: timestamp('ended_at', { withTimezone: true }),
    updatedAt: timestamp('updated_at', { withTimezone: true }).notNull().defaultNow(),
    /** The `game` frame: settings, players, the map (agent/src/node/aoe/rec.rs). */
    lobby: jsonb('lobby'),
    /** The `status` frame: live, ended, the clock, how much was read. */
    status: jsonb('status'),
    /** What the list shows, derived at ingest (lib/aoe/analysis.ts). */
    summary: jsonb('summary').$type<Record<string, unknown>>().notNull().default({}),
    ops: integer('ops').notNull().default(0),
  },
  (t) => [index('aoe_games_recent').on(t.startedAt)],
)

export const aoeOps = pgTable(
  'aoe_ops',
  {
    key: text('key')
      .notNull()
      .references(() => aoeGames.key, { onDelete: 'cascade' }),
    first: integer('first').notNull(),
    count: integer('count').notNull(),
    ops: jsonb('ops').$type<unknown[]>().notNull(),
  },
  (t) => [uniqueIndex('aoe_ops_first').on(t.key, t.first)],
)

// - aoe_names: the names the player taught for ids neither dataset knows
//   (core/aoe/catalogue.ts lays them over the fetched ones, so a taught name
//   wins). Kind is unit, building, tech, civ or map.
export const aoeNames = pgTable(
  'aoe_names',
  {
    kind: text('kind').notNull(),
    id: integer('id').notNull(),
    name: text('name').notNull(),
    at: timestamp('at', { withTimezone: true }).notNull().defaultNow(),
  },
  (t) => [primaryKey({ columns: [t.kind, t.id] })],
)

export const runnerJobs = pgTable(
  'runner_jobs',
  {
    /** GitHub's id for the job. */
    id: bigint('id', { mode: 'number' }).primaryKey(),
    /** The repository's name under the owner, as the host's verb takes it. */
    repo: text('repo').notNull(),
    runId: bigint('run_id', { mode: 'number' }).notNull(),
    name: text('name').notNull(),
    workflow: text('workflow'),
    labels: jsonb('labels').$type<string[]>().notNull(),
    status: text('status').$type<RunnerJobStatus>().notNull(),
    /** GitHub's word once completed: success, failure, cancelled, skipped. */
    conclusion: text('conclusion'),
    /** The runner that took it, ours or not. */
    runnerName: text('runner_name'),
    /**
     * Whether its run may have a runner here (lib/runners.ts `judgeRun`):
     * null until GitHub has been asked what started the run.
     */
    trusted: boolean('trusted'),
    /** Why not, when not. */
    trustNote: text('trust_note'),
    htmlUrl: text('html_url'),
    queuedAt: timestamp('queued_at', { withTimezone: true }).notNull(),
    startedAt: timestamp('started_at', { withTimezone: true }),
    completedAt: timestamp('completed_at', { withTimezone: true }),
    updatedAt: timestamp('updated_at', { withTimezone: true }).notNull().defaultNow(),
  },
  (t) => [
    check('runner_jobs_status_check', oneOf(t.status, RUNNER_JOB_STATUSES)),
    index('runner_jobs_status').on(t.status, t.queuedAt),
  ],
)

export const runners = pgTable(
  'runners',
  {
    /** As GitHub lists it and the machine runs it (lib/runners.ts `runnerName`). */
    name: text('name').primaryKey(),
    nodeId: text('node_id').notNull(),
    repo: text('repo').notNull(),
    labels: jsonb('labels').$type<string[]>().notNull(),
    /** GitHub's id for the registration: what removing it takes. */
    githubId: bigint('github_id', { mode: 'number' }).notNull(),
    /**
     * `starting`: registered, handed to the machine. `up`: the machine says
     * the runner is running. `ended`: it exited, was stopped, or never
     * started; `outcome` says which.
     */
    state: text('state').$type<RunnerState>().notNull(),
    /** The job it took, once that job's `in_progress` delivery named it. */
    jobId: bigint('job_id', { mode: 'number' }),
    outcome: text('outcome'),
    /** The runner release it ran. */
    version: text('version'),
    createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
    endedAt: timestamp('ended_at', { withTimezone: true }),
  },
  (t) => [
    check('runners_state_check', oneOf(t.state, RUNNER_STATES)),
    index('runners_state').on(t.state),
    index('runners_recent').on(t.createdAt),
  ],
)
