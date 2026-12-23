// The box's Claude tab (Apps › AI › Claude, loaded by
// modules/system/data/claude.ts): Remote Control, the sessions on it, and the
// CLI underneath. Its subject is not something the box serves to the house —
// it is the thing that maintains the box.
//
// Three sources, and the split between them is the interesting part:
//
//   the controller  Remote Control and every session on it. The controller
//                   runs the server as the operator's `daedalus-claude-rc`
//                   user unit (nix/stacks/daedalus/controller.nix):
//                   `claude.status` answers its state, pid, banner (version,
//                   environment id, spawn mode, ceiling), the live sessions,
//                   the login's dates and scopes and the model settings, and
//                   `claude.restart` is the restart. `claude.roster` is the
//                   roster (every transcript on disk, the background agents,
//                   the sessions it resumed, each live session's cost, the
//                   unit's accounting, the verbs' outcomes) and
//                   `claude.session` its three verbs. A controller that does
//                   not answer one of them is not running it, and the page
//                   says so rather than erroring.
//   Loki            Everything that HAPPENED: sessions starting, the
//                   connection dropping, the reconnect that followed, read
//                   by the controller (`system.remote.loki`) from the
//                   unit's `[HH:MM:SS]` event lines.
//   GitHub          Whether the version running is the current one, and what
//                   is in the releases between.

import type { Banner, Report, Roster, Settings } from '../../host/controller/generated'
import type { ClaudeSession } from '../agent/roster'
import type { VersionGap } from './github'

/* ── the facts the page draws ──────────────────────────────────────────── */

export type ClaudeFacts = {
  /** Remote Control as the controller reports it. */
  server: {
    /**
     * The agent's word — not-installed | off | starting | running | waiting |
     * stopped — or, when there is no report: `not-run` (the controller does
     * not run Remote Control), `no-report` (it does, and no report is fresh)
     * or `unreachable` (the controller did not answer).
     */
    state: string
    /** Why, in a line, when the state has a reason. */
    detail: string | null
    pid: number | null
    /** Milliseconds since the epoch. */
    startedAt: number | null
    /** Starts after the first, since the controller came up. */
    restarts: number | null
    /** The unit's own accounting, from the roster: every session under it. */
    memoryBytes: number | null
    cpuNsec: number | null
  }
  /** What the server printed about itself at start. All-null before it has. */
  remote: Banner
  sessions: ClaudeSession[]
  /** Every session this box could still be asked about; null before a roster came. */
  roster: Roster | null
  /** The login's plan and clocks (`expires_at` moves hourly; `refresh_expires_at` ends in a re-login). */
  credentials: Report['credentials']
  settings: Settings
  /** The `claude` the controller would start: the flake's pin. */
  cli: { version: string | null }
}

/* ── the events ───────────────────────────────────────────────────────── */

type RcEventKind = 'session' | 'drop' | 'reconnect' | 'refresh' | 'other'

export type RcEvent = { at: number; kind: RcEventKind; text: string }

/* ── the page ─────────────────────────────────────────────────────────── */

export type ClaudeData = {
  logState?: 'pending' | 'available' | 'unavailable' | 'disabled'
  facts: ClaudeFacts
  /** Whether the controller answered with a report; `facts.server` says why not. */
  reporting: boolean
  /** Why there is no roster, or null while the controller hands one over. */
  rosterMissing: string | null
  /** What the controller's session could not read for the roster, one line each. */
  rosterErrors: string[]
  events: RcEvent[]
  /** Drops in the window, which is the honest measure of "is it reachable". */
  drops: number
  gap: VersionGap
}

// ⚠ Nothing in this module may be imported as a VALUE by a component.
//
// It reaches the controller socket and Loki through node, and Vite's dev
// transform hands the browser a stub that throws the moment its named
// exports are destructured — at module evaluation, before any of it is
// called. So one value import from a view drags this whole file into the
// client graph and the page dies on hydration with the SSR markup already
// painted, which is the most confusing shape a failure can take: the content
// is on screen and then goes.
//
// Views import TYPES only (`import type { … }`, erased under
// verbatimModuleSyntax) and reach the data through a server function. Every
// other data module here follows the same rule (host/boundary.test.ts holds
// it for src/modules). Anything derived from this
// payload that a view wants lives beside the view, not here.
