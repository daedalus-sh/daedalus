// What the deploy platform's operations answer, as the pages read them.
//
// The app computed these until 6.8.6; the controller answers them now
// (agent/deploy, agent/src/service/web/deploy), and these are the shapes its
// replies keep, byte for byte (6.8.1's recorded exchanges). They stay here,
// as types alone, because the server functions in server/{registry,builds,
// settings}.ts still declare each operation's request and reply for the
// browser build (controller-web/build.mjs) and the authorize-only gate. They
// go with the app at 6.10.

import type { AppAccess } from '../../host/access'
import type { ApplyStatus } from '../../host/apply'
import type { ManifestTask } from '../../host/nix-manifest'
import type { RootAnswer } from '../../host/root'
import type { AccessWindow } from '../access-window'
import type { ActivityRow } from '../activity-lines'
import type { Detection } from '../build-detect'
import type { BuildSummary, LiveBuild } from '../build-display'
import type { BuildStats } from '../build-stats'
import type { BuildState } from '../builds'
import type { ManualRow } from '../dashboard/update-rows'
import type { EnvVar } from '../env-groups'
import type { ExternalApp, ProviderStatus } from '../external-apps'
import type { RepoBuild } from '../readiness'
import type { Result } from '../result'
import type { SetupProgress } from '../setup-progress'
import type { AppStage } from '../stage'
import type { EnvVar as RegistryVar } from './env-vars'
import type { AppSecretKey } from './secret-keys'

// ── the shared pieces ──────────────────────────────────────────────────────
export type { AccessWindow, RootAnswer }

/** An app's container and traffic, at a glance. */
export type AppStatus = {
  state: 'running' | 'attention' | 'stopped' | 'unknown'
  containerUp: boolean | null
  healthy: boolean | null
  rpm: number | null
  spark: number[]
}

type ResourceGauge = { used: number | null; limit: number | null; spark: number[] }

export type AppResources = {
  cpu: ResourceGauge
  memory: ResourceGauge
  pids: ResourceGauge
  oomKills: number | null
}

export type AppDatabase = {
  sizeBytes: number | null
  sizeTrend: number[]
  connections: number | null
  maxConnections: number | null
  connectionLimit: number | null
  commitsPerSec: number | null
  rollbacksPerSec: number | null
  rollbackPct: number | null
  cacheHitPct: number | null
  tuples: {
    fetched: number | null
    inserted: number | null
    updated: number | null
    deleted: number | null
  }
  deadlocks: number | null
  tempBytes: number | null
  cluster: { label: string; value: number }[]
}

export type AppVpn = {
  up: boolean | null
  ip: string | null
  city: string | null
  country: string | null
  forwardedPort: number | null
  uptime24h: number | null
  history: number[]
}

/** A clone under the projects root, as the workspaces snapshot reports it. */
export type Workspace = {
  name: string
  remote: string | null
  branch: string | null
  head: string | null
  headAt: string | null
  dirty: boolean
  ahead: number | null
  behind: number | null
  sync: { result: string; detail: string; at: string } | null
}

/** The deploy unit's last record (/var/lib/app-deploy/<name>). */
export type DeployRecord = {
  app: string
  digest: string
  result: string
  httpCode: string | null
  startedAt: string | null
  finishedAt: string | null
  durationMs: number | null
  previousDigest: string | null
}

/** Shotter's pointer to the screenshot run a deploy fired. */
export type DeployShot = {
  runId: string | null
  digest: string | null
  ok: boolean
  at: number | null
  v: string
}

export type AuthMode = 'native' | 'none' | 'proxy'
export type SourceMode = 'registry' | 'local'
export type BuildStrategy = 'railpack' | 'auto' | 'dockerfile'
export type BuildPublish = 'live' | 'candidate'

// ── apps.list ──────────────────────────────────────────────────────────────

export type AppListRow = {
  name: string
  stage: AppStage
  isNew: boolean
  managedInNix: boolean
  sourceMode: SourceMode
  description: string
  hasIcon: boolean
  hostname: string
  authMode: AuthMode
  postgres: boolean
  drift: string[]
  deployed: { at: string; result: 'ok' | 'failed'; digest: string } | null
  status: AppStatus
}

export type AppListData = {
  applyStatus: ApplyStatus
  offboxStatus: ProviderStatus[]
  external: (ExternalApp & { hasIcon: boolean; workspace: Workspace | null })[]
  apps: AppListRow[]
  metricsState?: string | undefined
}

// ── apps.get ───────────────────────────────────────────────────────────────

export type AppDetailRecord = {
  name: string
  stage: AppStage
  managedInNix: boolean
  sourceMode: SourceMode
  deployEnable: boolean
  image: string | null
  effectiveImage: string
  awaitingImage: boolean
  hostname: string | null
  effectiveHostname: string
  description: string
  hasIcon: boolean
  postgres: boolean
  objectStorage: boolean
  litellm: boolean
  prometheus: boolean
  mail: boolean
  operatorSecrets: boolean
  limitCpus: number | null
  limitMemoryMb: number | null
  limitPids: number | null
  authMode: AuthMode
  authHealthPath: string | null
  authIsolated: boolean
  authAllowedGroups: string[] | null
  authBypassRule: string | null
  egressContainer: string | null
  egressHostPort: number | null
  notes: Record<string, string>
  buildOnBox: boolean
  buildStrategy: BuildStrategy
  buildPublish: BuildPublish
  railpackEnv: Record<string, string>
  githubRepoId: number | null
  updatedAt: string
  envVars: { key: string; value: string; note: string | null }[]
  tasks: { id: string; schedule: string; command: string[]; timeoutSec: number }[]
}

export type AppDetailData = {
  applyStatus: ApplyStatus
  repo: string
  workspace: Workspace | null
  workspaceRoot: string
  takenHostnames: string[]
  reservedLabels: Record<string, string>
  lastDeploy: DeployRecord | null
  pullBroken: boolean
  deployShot: DeployShot | null
  drift: string[]
  status: AppStatus | null
  setup: SetupProgress | null
  app: AppDetailRecord
  metricsState?: string | undefined
}

// ── registry.app_tab ───────────────────────────────────────────────────────

/** One task as the tab renders it: what it is, and how its last run ended. */
export type TaskRow = {
  id: string
  /** The raw systemd calendar string, shown as itself next to the sentence. */
  schedule: string
  /** That string in words, or an admission that it was not recognised. */
  scheduleText: string
  command: string[]
  timeoutSec: number
  /** `app-<name>-task-<id>` — the unit pair, and the Loki `unit` label. */
  unit: string
  /** When the timer last elapsed; null when it has not fired since boot, or has no unit yet. */
  lastRunAt: string | null
  nextRunAt: string | null
  /** systemd's verdict and exit status; both null unless there is a run to describe. */
  result: string | null
  exitStatus: number | null
}

export type TasksPayload = {
  tasks: TaskRow[]
  /** Whether the app has a container to exec into at all. */
  running: boolean
}

type EnvPayload = {
  available: boolean
  takenAt: string | null
  vars: (Pick<EnvVar, 'key' | 'origin' | 'group' | 'secret'> & {
    note: string | null
    value: string | null
  })[]
}

type DeployRow = {
  id: string
  digest: string
  result: string
  httpCode: string | null
  startedAt: string
  durationMs: number
  revision: string | null
  shortRevision: string | null
  commitUrl: string | null
  imageCreatedAt: string | null
  isCurrent: boolean
}

/** One tab of the app page, discriminated by `kind` so a tab cannot read another's payload. */
export type AppTabData =
  | {
      kind: 'overview'
      resources: AppResources
      dbSize: number | null
      logs1h: number | null
      /** The last successful box build, for the detection line; null when there is none. */
      build: {
        summary: BuildSummary
        detection: Detection | null
        warningCount: number
      } | null
    }
  | {
      kind: 'deployments'
      logState?: 'pending' | 'available' | 'unavailable' | 'disabled'
      activity: ActivityRow[]
      deployments: DeployRow[]
      builds: BuildSummary[]
    }
  | { kind: 'access'; access: AppAccess }
  | { kind: 'secrets'; env: EnvPayload; secrets: AppSecretKey[] }
  | { kind: 'variables'; secrets: AppSecretKey[] }
  | { kind: 'logs' }
  | { kind: 'database'; database: AppDatabase }
  | { kind: 'vpn'; vpn: AppVpn }
  | { kind: 'tasks'; tasks: TasksPayload }
  | { kind: 'settings' }

export type AppTabRequest = { name: string; tab: string; accessWindow: AccessWindow }

// ── the create form ────────────────────────────────────────────────────────

/** A repository the GitHub App can see, for the create form's picker. */
export type Repo = {
  name: string
  description: string | null
  private: boolean
  archived: boolean
  language: string | null
  pushedAt: string | null
  htmlUrl: string
}

export type NewAppOptions = {
  repos: Repo[]
  error: string | null
  taken: string[]
  reservedLabels: Record<string, string>
}

export type AppPreflight = {
  effectiveImage: string
  imageState: 'missing' | 'present' | 'unverifiable'
  repoBuild: RepoBuild
}

export type RepoLink = Result<{ repoId: number; fullName: string | null }>

export type CreatedApp = { name: string; link: RepoLink }

// ── builds ─────────────────────────────────────────────────────────────────

export type BuildNowResult = Result<{ id: string; sha: string; existing: boolean }>
export type CancelBuildResult = Result<null>

/** A webhook delivery, as the Builder's GitHub board lists it. */
export type Delivery = {
  id: string
  event: string
  action: string | null
  outcome: string
  receivedAt: string
}

/** A build that posted a check run or a Deployment. */
export type ReportedBuild = {
  id: string
  app: string
  sha: string
  state: BuildState
  checkRunId: number | null
  deploymentId: number | null
  /** The final state reached GitHub. */
  reported: boolean
  createdAt: string
}

export type BuilderUnit = {
  unit: string
  active: string
  sub: string
  result: string | null
  lastExitAt: string | null
}

/** The builder's own snapshot (BuildKit, its dataset, the toolchain cache, its units). */
export type BuilderFacts = {
  buildkit: {
    version: string | null
    reachable: boolean
    cacheBytes: number | null
    reclaimableBytes: number | null
  }
  storage: {
    dataset: string
    mountpoint: string
    mounted: boolean
    usedBytes: number | null
    quotaBytes: number | null
  }
  mise: { app: string; bytes: number | null }[]
  fence: { loaded: boolean | null }
  credential: { wellFormed: boolean | null }
  units: BuilderUnit[]
}

export type BuilderSnapshot = {
  facts: BuilderFacts | null
  missing: 'absent' | 'broken' | 'stale' | null
  generatedAt: string | null
}

/** The minter's installation, without its token. */
export type PublicInstallation = {
  version: 1
  state: 'ok' | 'not-installed' | 'error' | 'untrusted'
  reason: string | null
  installationId: number | null
  account: { login: string; id: number } | null
  repositorySelection: string | null
  expiresAt: string | null
  /** What the minter wanted but the installation was not granted. */
  missingPermissions: string[]
  mintedAt: string
  hasToken: boolean
}

/** The image-update run's state (host/image-update.ts's status file), as the toolchain board shows it. */
export type ImageUpdateStatus = {
  id: string | null
  targets: string[]
  state: 'idle' | 'running' | 'done' | 'failed'
  phase: string
  error: string
  moves: {
    container: string
    repo: string
    fromTag: string
    fromDigest: string
    toTag: string
    toDigest: string
    changed: boolean
  }[]
  startedAt: string | null
  finishedAt: string | null
  commit: string | null
}

export type BuilderData = {
  logState?: 'pending' | 'available' | 'unavailable' | 'disabled'
  now: LiveBuild[]
  history: BuildStats & { days: number }
  toolchain: { rows: ManualRow[]; status: ImageUpdateStatus; apps: string[] }
  machinery: BuilderSnapshot
  github: {
    deliveries: Delivery[]
    rejected24h: number | null
    installation: (PublicInstallation & { stale: boolean }) | null
    rateLimit: { limit: number; remaining: number; resetAt: string } | null
    reported: ReportedBuild[]
  }
}

// ── settings › the GitHub App's trusted accounts ───────────────────────────

export type TrustOutcome = { ok: true } | { ok: false; reason: string }

// ── off-box sites ──────────────────────────────────────────────────────────

/** One site's platform, asked afresh: Pages' publishes, or Vercel's domains and deploys. */
export type OffboxDetail =
  | { kind: 'pages'; detail: import('../external-apps').PagesDetail }
  | { kind: 'vercel'; detail: import('../external-apps').VercelDetail }

// ── an edit to one app (registry.save_app) ─────────────────────────────────

/**
 * An edit to one app, as the Settings, Variables and Tasks tabs send it. Each
 * key absent is left alone; `tasks` and `env` are the whole list, in authored
 * order. The controller validates it (agent/deploy), field by field.
 */
export type AppPatch = Partial<{
  stage: AppStage
  image: string | null
  hostname: string | null
  description: string
  postgres: boolean
  objectStorage: boolean
  litellm: boolean
  prometheus: boolean
  mail: boolean
  deployEnable: boolean
  authMode: AuthMode
  authHealthPath: string | null
  limitCpus: number | null
  limitMemoryMb: number | null
  limitPids: number | null
  tasks: ManifestTask[]
  env: RegistryVar[]
}>
