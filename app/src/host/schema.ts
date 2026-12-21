import { integer, jsonb, pgTable, text, timestamp, uuid } from 'drizzle-orm/pg-core'
import type { ProviderKind } from '../lib/providers/kinds'
import type { ModelPolicies } from '../lib/providers/policy'
import type { PowerWanted, ProviderPin } from './controller/generated'

// Small keyed state the NixOS side does not consume: the operator's
// preferences (the theme, the off-box project list, this box's provider
// policy), drafts on their way to the site repo (site.json's), and the engine's
// own bookkeeping (the last build sweep, failed GitHub reports, an in-flight
// App creation, the local login's setup token and cookie secret).
// lib/repo/settings.ts `SETTING_KEYS` is the complete list.
//
// The dividing line matters and is the whole reason this table exists.
// Anything nix reads — the domain, the network, which modules are on, the app
// registry — belongs in the site repo, where a change is a commit and a
// rebuild. Anything nix does NOT read belongs here, where a change is an
// UPDATE and nothing rebuilds.
// Putting the theme in the site repo would mean a NixOS generation per colour
// swap; putting the domain here would mean a setting the system never obeys.
//
// Deliberately a key/value table rather than one column per key: these are
// read individually by name, never queried across, and a new key should not
// be a migration. The value is jsonb so an entry can be an object (a theme
// preset is one) without a second encoding to get wrong.
export const settings = pgTable('settings', {
  key: text('key').primaryKey(),
  value: jsonb('value').notNull(),
  updatedAt: timestamp('updated_at', { withTimezone: true }).notNull().defaultNow(),
})

// The MCP tokens lived here until 6.9.5: they are the controller's now
// (agent/store, ownership/mcp.rs), and 0038 dropped the table.

// The break-glass local admins (core/local-login.ts).
//
// Dormant by construction: nothing reads or writes this table unless
// site.json's `auth.localLogin` is true, and on a box behind Pocket ID it is
// absent. When it is on, one row is one operator who can sign in with a
// password instead of a passkey — the way back into the control plane when
// the IdP is down, and the first door on a fresh install before an IdP
// exists. A local admin is implicitly in `admins`.
//
// `passwordHash` is argon2id (the PHC string, parameters included), which is
// the one place in this schema a real password hash is warranted: unlike an
// MCP token the value WAS chosen by a person, so there is a dictionary to slow
// down. `username` is the actor every write is recorded under, namespaced as
// `local:<username>` so a record says which door it came through.
export const localAdmins = pgTable('local_admins', {
  id: uuid('id').primaryKey().defaultRandom(),
  username: text('username').notNull().unique(),
  passwordHash: text('password_hash').notNull(),
  createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
  lastLoginAt: timestamp('last_login_at', { withTimezone: true }),
})

// The machines the box has decided about (lib/repo/nodes.ts). A row is born
// when an admin approves a key the controller holds pending — the agent on
// the box, which every machine links to (host/controller/nodes.ts).
//
// A row is a machine's KEY, not its address: the agent generates an ed25519
// keypair at install and presents it on every connection, and `id` is the
// first sixteen hex characters of the public key's SHA-256. Hostnames change
// and leases move; the key is what the box trusts, and `state` is what the
// box has decided about it: `approved` is a machine the box acts on,
// `revoked` a key it has turned away, kept rather than deleted so its
// history still explains itself. The facts beside the key are the last the
// controller observed, kept because the controller forgets on a restart.
//
// Since 6.3.6 the rows are the controller's alone (host/machines-shapes.ts
// keeps the table's shape; the vocabulary below stays here).
export const NODE_STATES = ['approved', 'revoked'] as const
export type NodeState = (typeof NODE_STATES)[number]

// The credential a phone or tablet presents to /api/v1 (host/node-tokens.ts):
// one per node, replaced when the device pairs again, deleted with a revoke,
// a forget or the node's own leave. Stored by SHA-256 digest; the token
// exists once, in the pairing's answer. `lastUsedAt` is the only thing a call
// writes. No foreign key since 6.3.6: the machines are no longer a table here.
export const nodeTokens = pgTable('node_tokens', {
  nodeId: text('node_id').primaryKey(),
  tokenHash: text('token_hash').notNull().unique(),
  createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
  lastUsedAt: timestamp('last_used_at', { withTimezone: true }),
})

// The single-use tickets behind "Add a phone or tablet" (host/pair.ts): each
// names the confined wg-easy client made for it and the admin who made it.
// Stored by digest. A redeem stamps `spentAt` before it checks anything, so a
// ticket is spent by its first use, right or wrong; the row goes when the
// pairing completes, or with its client when it never does (the sweep).
export const nodePairTickets = pgTable('node_pair_tickets', {
  ticketHash: text('ticket_hash').primaryKey(),
  clientId: integer('client_id').notNull().unique(),
  /** The device's address inside the tunnel, as wg-easy assigned it. */
  address: text('address').notNull(),
  createdBy: text('created_by').notNull(),
  expiresAt: timestamp('expires_at', { withTimezone: true }).notNull(),
  spentAt: timestamp('spent_at', { withTimezone: true }),
  createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
})

// A logged-in machine's WireGuard client of the box's wg-easy (host/enroll.ts):
// which client is whose, so a log-out, a revoke or a forget deletes the right
// one. Its own table rather than a column on `nodes`, and no foreign key: a
// forgotten node's row goes before its client does when wg-easy cannot be
// reached, and this row is what a later attempt deletes it from.
export const nodeTunnels = pgTable('node_tunnels', {
  nodeId: text('node_id').primaryKey(),
  /** wg-easy's client id. */
  clientId: integer('client_id').notNull().unique(),
  /** The machine's address inside the tunnel, as wg-easy assigned it. */
  address: text('address').notNull(),
  createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
})

// The single-use codes an admin's Confirm hands a machine's loopback, and its
// service redeems at /api/agent/enroll with the PKCE verifier (host/enroll.ts).
// Stored by digest, never the code itself; a redeem deletes the row before it
// checks anything, so a code is spent by its first use, right or wrong. The
// controller's pin and address are the public half of the answer, fixed at
// Confirm; the tunnel's private key is read from wg-easy at redeem, never kept.
export const enrollCodes = pgTable('enroll_codes', {
  codeHash: text('code_hash').primaryKey(),
  nodeId: text('node_id').notNull(),
  clientId: integer('client_id').notNull(),
  /** PKCE S256, from the page the admin confirmed. */
  challenge: text('challenge').notNull(),
  controllerPin: text('controller_pin').notNull(),
  controllerAddress: text('controller_address').notNull(),
  expiresAt: timestamp('expires_at', { withTimezone: true }).notNull(),
  createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
})

/**
 * One provider on a node: where it listens, whether to offer it, what to call
 * its models — and its lifecycle, which the agent hears (lib/agent/policy.ts
 * `wirePolicy`): the release the box pinned (the agent takes no
 * `provider_install` of another), whether it should run, and whether it
 * starts on its own. The controller's install and power flows write those three
 * (6.3.6); a save that leaves them out keeps them
 * (the controller's `keep_lifecycle`, agent/src/controller/decisions.rs).
 */
export type ProviderPolicy = {
  port?: number
  offer?: boolean
  models?: ModelPolicies
  pin?: ProviderPin
  wanted?: PowerWanted
  alwaysOn?: boolean
}

/**
 * The per-node policy. Every key optional: the agent's defaults stand for
 * a key that is not set, and the page shows those defaults as the value.
 */
export type NodePolicy = {
  /** What the pages call the machine instead of its hostname. */
  displayName?: string
  /**
   * What the pages call a phone's watch (lib/agent/accessory.ts), which has no
   * row of its own: unset, the name the watch reports. Only the pages read
   * it; neither the controller nor the phone ever hears it.
   */
  watchName?: string
  /**
   * What the machine is called ON THE NETWORK: a DNS label
   * (lib/nodes-file.ts NODE_NAME_RE), unique among approved nodes. Unset,
   * the hostname slugified. pi-hole gives the lease this name (the box
   * writes the dnsmasq line, machines_owner/tail.rs), and nix reads it from
   * site/nodes.json.
   */
  name?: string
  /**
   * Add the machine's current address to its dnsmasq line, so the pool
   * keeps handing it that address. Off, the name follows whatever lease
   * the machine gets. No page sets this yet.
   */
  pinAddress?: boolean
  /**
   * The providers this machine offers and on which port, by kind
   * (lib/providers/kinds.ts NODE_PROVIDER_KINDS). `offer` false keeps the
   * provider out of site/nodes.json (nothing on the box dials it) without
   * forgetting the port; an absent key means the kind's own default port
   * and not offered. The agent hears the port, never `offer` nor `models`
   * — the per-model curation (alias, offered, mode; lib/providers/policy.ts)
   * is the gateway sync's to read.
   */
  providers?: Partial<Record<ProviderKind, ProviderPolicy>>
  /** Hold the machine awake. The agent's default is true. */
  awakeHold?: boolean
  /** Run `claude remote-control` in the user's session. The agent's default is true. */
  claudeRemoteControl?: boolean
  /** The directory the server runs in. Unset, the tray picks the most recently used trusted project. */
  claudeWorkdir?: string
  /**
   * santree on this machine may open its projects on the box: the agent
   * pipes it to the session host, whose allow-list the controller writes from
   * this. A shell on the box. Unset is off.
   */
  santree?: boolean
  /**
   * Machine Link Down alerts when this machine's link to the controller is
   * down. The controller labels it in /nodes/metrics; the machine never
   * hears it. Unset is on: off suits a laptop that sleeps or leaves home.
   */
  alertLinkDown?: boolean
  /**
   * The game readers on this machine: League of Legends, Age of Empires II
   * and the picture of the game window (Daedalus 1.0 wave 6.3.7). Unset is
   * on; the machine's own `allow` list can still refuse each.
   */
  gameReaders?: boolean
  /**
   * The agent release the box applies on this machine, `<major>.<minor>.<patch>`
   * (Daedalus 1.0 wave 6.3.8). The agent keeps the newest signed release ready
   * and installs one only when this names it, never an older one; unset, it
   * installs nothing (an agent before 0.40.0 installs the newest by itself).
   */
  agentPin?: string
  /**
   * The parts nothing in the machine reports — case, cooler, power supply —
   * chosen from lib/hardware/catalog.ts by id. Only the pages read these;
   * the agent never hears them.
   */
  hardware?: { case?: string; cooler?: string; psu?: string; finish?: string }
  /**
   * The machine runs GitHub Actions runners for the box (core/runners/): a
   * job of a repository the GitHub App is installed on runs there as the
   * machine's logged-in user. Unset is off.
   */
  runners?: boolean
  /** How many run at once; unset is one (lib/runners.ts `parallelOf`). */
  runnersParallel?: number
  /**
   * The release of GitHub's runner for this machine, which the box moves to
   * the newest by itself (machines_owner/tail.rs). No page sets it.
   */
  runnersPin?: ProviderPin
}

// ── GitHub Actions runners (core/runners/) ───────────────────────────────────
//
// Jobs that ask for a self-hosted runner, as the GitHub App's `workflow_job`
// deliveries tell them, and the runners the box started for them on the
// operator's machines.
//
// - runner_jobs: one row per job, by GitHub's id, from `queued` to
//   `completed`. The queue the dispatcher reads is its `queued` rows; the
//   rest is the Runners tab's history, kept `JOBS_KEPT_DAYS`.
// - runners: one row per runner the box registered. A runner takes one job
//   and is gone, so a row is also one run: where it ran, what GitHub called
//   it, which job it took (named by that job's `in_progress` delivery) and
//   how it ended.

export const RUNNER_JOB_STATUSES = ['queued', 'in_progress', 'completed'] as const
export type RunnerJobStatus = (typeof RUNNER_JOB_STATUSES)[number]

export const RUNNER_STATES = ['starting', 'up', 'ended'] as const
export type RunnerState = (typeof RUNNER_STATES)[number]
