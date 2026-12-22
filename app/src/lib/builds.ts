// The root helper's `build` verb: what this container asks the host builder
// to do, and what the host says back. Client-safe on purpose — the build page
// renders statuses and log tails in the browser. The host half (starting the
// build, reading the status and the log) is host/build-verb.ts.
//
// The request id is the builds row id, not the helper's run id: the host names
// the log `<id>.log` and stamps the status with it, and the queue matches the
// status back to its row by that id.

export const BUILD_SHA_RE = /^[0-9a-f]{40}$/

export const BUILD_STRATEGIES = ['auto', 'railpack', 'dockerfile'] as const
export const BUILD_PUBLISH_MODES = ['live', 'candidate'] as const
export const BUILD_REQUESTERS = ['webhook', 'sweep', 'operator'] as const
export const BUILD_STATES = [
  'queued',
  'cloning',
  'detecting',
  'checking',
  'building',
  'publishing',
  'succeeded',
  'failed',
  'cancelled',
  'superseded',
] as const

export type BuildStrategy = (typeof BUILD_STRATEGIES)[number]
export type BuildPublish = (typeof BUILD_PUBLISH_MODES)[number]
export type BuildRequester = (typeof BUILD_REQUESTERS)[number]
export type BuildState = (typeof BUILD_STATES)[number]

/** Handed to the host and not yet finished. `queued` is not one: nothing has started. */
export const ACTIVE_BUILD_STATES: readonly BuildState[] = [
  'cloning',
  'detecting',
  'checking',
  'building',
  'publishing',
]
export const isActiveBuildState = (s: BuildState): boolean => ACTIVE_BUILD_STATES.includes(s)
// Every limit below is nix/stacks/daedalus/host/build.sh's own (its buildEnv
// jq check), so a request this decoder passes is one the host accepts.
export const BUILD_ENV_RAILPACK_RE = /^RAILPACK_[A-Z0-9_]{1,55}$/
export const BUILD_ENV_VALUE_MAX = 512
export const BUILD_ENV_ENTRIES_MAX = 40

// ── the Railpack switches, identical on the host ───────────────────────────
//
// nix/stacks/daedalus/host/build.sh holds the same rule as one assignment,
// RAILPACK_KNOBS (RAILPACK_KNOB_PATTERNS as JSON). The host refuses on its own
// whatever this file refuses, because the container can write a request
// directly. builds.test.ts reads that assignment out of the host file when it
// can see one and fails on any difference; change both together.

/**
 * A value pattern runs twice: here as a JavaScript RegExp and on the host in
 * jq's Oniguruma. So each is written in what the two read alike — ASCII classes
 * (`[0-9]`, never `\d`, which Oniguruma widens to every Unicode digit),
 * lookahead but no lookbehind, no flags — and only ever meets a single-line
 * value (both sides refuse line breaks first, and Oniguruma's `$` also matches
 * before a final newline).
 */
type Knob = { pattern: string; says: string }

const FLAG: Knob = { pattern: '^(?:true|false|1|0)$', says: 'true, false, 1 or 0' }
// Railpack splits a list on single spaces (core/app/environment.go).
const APT_PACKAGE = '[a-z0-9][a-z0-9+.-]*(?:=[A-Za-z0-9.+~:-]+)?'
const APT_PACKAGES: Knob = {
  pattern: `^${APT_PACKAGE}(?: ${APT_PACKAGE})*$`,
  says: 'Debian package names, one space apart',
}

/**
 * The Railpack switches (v0.39.0) this box passes on, with the values each may
 * take. Only switches that tune how Railpack builds: every `*_CMD`, the config
 * file and the install patterns change what runs, and that belongs in the
 * repo's railpack.json, where it is reviewed with the code. RAILPACK_PACKAGES
 * is left out too: a mise package can name a backend that runs its own install
 * code, and `railpack prepare` resolves it on the host.
 */
const RAILPACK_KNOBS = new Map<string, Knob>([
  ['RAILPACK_PRUNE_DEPS', FLAG],
  ['RAILPACK_NODE_PLAYWRIGHT_INSTALL', FLAG],
  ['RAILPACK_NO_SPA', FLAG],
  [
    'RAILPACK_DISABLE_CACHES',
    {
      pattern: '^(?:\\*|[A-Za-z0-9_.:-]+(?: [A-Za-z0-9_.:-]+)*)$',
      says: 'cache names one space apart, or *',
    },
  ],
  [
    'RAILPACK_SPA_OUTPUT_DIR',
    {
      // Joined onto /app and served: nothing may climb out of the app. Not
      // absolute, and no `..` segment anywhere.
      pattern: '^(?!/)(?!(?:.*/)?\\.\\.(?:/|$))[A-Za-z0-9._/-]{1,200}$',
      says: 'a directory inside the repo, such as dist',
    },
  ],
  [
    'RAILPACK_NODE_VERSION',
    {
      pattern: '^[0-9]{1,3}(?:\\.[0-9]{1,4}){0,2}$',
      says: 'a Node version number, such as 24 or 24.18.1',
    },
  ],
  ['RAILPACK_BUILD_APT_PACKAGES', APT_PACKAGES],
  ['RAILPACK_DEPLOY_APT_PACKAGES', APT_PACKAGES],
])

const KNOB_RES = new Map([...RAILPACK_KNOBS].map(([name, k]) => [name, new RegExp(k.pattern)]))

export const RAILPACK_KNOB_NAMES: readonly string[] = [...RAILPACK_KNOBS.keys()]

/**
 * Why a well-formed name (it passed RAILPACK_*) is still refused, as the rest
 * of a sentence that starts "<NAME> is", or null.
 */
export function buildEnvNameRefusal(name: string): string | null {
  if (name.endsWith('_CMD')) {
    return "a command, and start, build and install commands belong in the repo's railpack.json"
  }
  if (!RAILPACK_KNOBS.has(name)) {
    return `not a Railpack switch this box passes on (${RAILPACK_KNOB_NAMES.join(', ')})`
  }
  return null
}

/** What a Railpack switch's value must be, when this one is not; null when it fits. */
export function railpackValueRefusal(name: string, value: string): string | null {
  const knob = RAILPACK_KNOBS.get(name)
  const re = KNOB_RES.get(name)
  return knob === undefined || re === undefined || re.test(value) ? null : knob.says
}

export type BuildChecks = {
  /** The check scripts that ran, in order. */
  ran: string[]
  /** The one that failed, when one did. */
  failed: string | null
}

// ── decoders ────────────────────────────────────────────────────────────────

// ── logs ────────────────────────────────────────────────────────────────────
