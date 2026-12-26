import type { SiteField } from '../core/site'
import type { RosterPlayer } from './module-switch'
import type { NodesBinding } from './nodes-file'
import type { Result } from './result'

// The types the actions name: what each takes and answers, as it is declared
// (agent/controller-core/src/operations/). The generated files in server/ take
// their types from here, and so does a page that names one.

export type {
  Account,
  BoxSettings,
  GithubAppApply,
  GithubAppDiscard,
  GithubAppStart,
  GithubAppStatus,
  IntegrationStatus,
  NixosRelease,
  OperatorAccount,
  Profile,
  ProfileRead,
  ZoneList,
} from '../core/settings/types'
export type { SiteEdit, SiteState } from '../core/site'
export type { NetworkDraft, NetworkEdit } from '../core/site/network-edit'
export type { ApplyStatus } from '../host/apply'
export type { ControllerLink } from '../host/controller/client'
export type {
  ActionOutcome,
  Activity,
  ActivityAsk,
  AppPlaces,
  Broke,
  BuildCommit,
  Command,
  CommandOk,
  CopyList,
  EndingList,
  HealthAsk,
  HealthDays,
  Look,
  Methods,
  OwnHome,
  PlacedApp,
  Playing,
  RunList,
  SessionAction,
  ToolsPage,
  Verdict,
  WaitingList,
} from '../host/controller/generated'
export type { SyncSummary } from '../host/gateway-sync'
export type { NodePolicy } from '../host/node-policy'
export type { ApplyPlan, PendingApply } from '../host/pending-apply'
export type { RootAnswer } from '../host/root'
export type { SessionHostLine } from '../host/session-host'
export type {
  EngineUpdateStatus,
  ImageUpdateStatus,
  PinOutcome,
  RebootAnswer,
  ToolCopyOutcome,
  ToolsChange,
  ToolsUpdateStatus,
  UpdateOutcome,
  VersionOutcome,
  VersionUpdateStatus,
} from '../host/update-status'
export type { BridgeReport } from '../modules/communications/data/bridge'
export type { MatrixReport } from '../modules/communications/data/matrix'
export type { ImagesData, PackagesData } from './apps/registries'
export type {
  AppDetailData,
  AppListData,
  AppPreflight,
  AppTabData,
  BuilderData,
  BuildNowResult,
  CancelBuildResult,
  CreatedApp,
  NewAppOptions,
  OffboxDetail,
  TrustOutcome,
} from './apps/replies'
export type { BuildSummary, BuildView, LiveBuild } from './build-display'
export type { BuildSettingsPatch } from './build-settings'
export type { AccessorySystemData } from './dashboard/accessory-system'
export type { BoxHead } from './dashboard/box-head'
export type { VersionGap } from './dashboard/github'
export type { MachinesData } from './dashboard/machines'
export type { NodeClaudeData } from './dashboard/node-claude'
export type { NodeSystemData } from './dashboard/node-system'
export type { UpdateNotes } from './dashboard/update-rows'
export type { ExternalApp } from './external-apps'
export type { ChosenKind, KeptPart, KeptParts, KeptPicture, PartToSave } from './hardware/kept'
export type { LogSource } from './log-source'
export type { McpTokenRow } from './mcp'
export type { ModuleSwitch } from './module-switch'
export type { ModuleTabs } from './modules/faces'
export type { ModuleManifest } from './modules/manifest'
export type { ProviderKind, ProviderModel } from './providers/kinds'
export type { BoxProviderPolicy, ResolvedModel } from './providers/policy'
export type { Source, SourceFound, SourceKind, SourceModel } from './providers/sources'
export type { RailBadges } from './rail-badge'
export type { NodeRow } from './repo/nodes'
export type { Result } from './result'
export type { Site } from './site'
export type { ThemeChoice } from './theme'
export type { QueueItem } from './update-queue'

/** What became of a choice for an app on another computer. */
export type Placing = { ok: true } | { ok: false; reason: string }

export type BuildPageApp = {
  name: string
  stage: string
  effectiveHostname: string
  /** The facts the app rail needs to decide its conditional sections. */
  postgres: boolean
  egressContainer: string | null
  buildOnBox: boolean
}

export type RetryReportResult = Result<null>

export type BuildSettingsResult = Result<null>

// The catalog: every app, connector and package this box can run, on or off,
// what each needs, the setup done by hand and what removing it keeps.

/** One need, and whether this box meets it now (null: a machine's capability). */
export type CatalogNeed = {
  need: string
  kind: 'role' | 'module' | 'capability'
  target: string
  /** The module that meets it now, if one. */
  by: string | null
  /** The modules that would meet it. */
  candidates: string[]
  /** `block`: it cannot run without it. `degrade`: it runs and loses what `reason` says. */
  missing: string
  reason: string
  met: boolean | null
}

/** One setup step, in order. */
export type SetupStep = {
  id: string
  text: string
  /** Its own https link, or the module's page while it runs; null otherwise. */
  url: string | null
  /** Plain values to enter, never a secret. */
  values: Record<string, string>
  /** The vault file it returns, under the module's own folder. */
  slot: string | null
  /** How to tell it is done, where the box cannot see. */
  verify: string | null
  /** `provided`/`missing`: the vault file is there or not. `manual`: see `verify`. */
  state: 'provided' | 'missing' | 'manual'
}

export type CatalogEntry = {
  name: string
  icon: string
  kind: string
  /** `app`, `connector` or `package`. */
  form: string
  enabled: boolean
  needs: CatalogNeed[]
  setup: SetupStep[]
  /** A package's members, switched with it. */
  parts: string[]
  /** What stops with it, predicted from its manifest's provenance. */
  impact: { runs: string[]; units: string[] }
  /** What removing it keeps: state directories, databases, vault files. */
  retained: { state: string[]; databases: string[]; slots: string[] }
}

export type Catalog = { entries: Record<string, CatalogEntry> }

export type SetupSteps = {
  module: string
  name: string
  enabled: boolean
  setup: SetupStep[]
  needs: CatalogNeed[]
  retained: CatalogEntry['retained']
}

// Server › Network › Addresses, Inbound and Outbound: each web app's reach and sign-in,
// each VPN exit and its tenants, each direct client's approved forward
// proxies, and the source that won each choice.

export type Reach = 'home' | 'public'

export type SignIn = 'box' | 'own' | 'none'

export type InboundRoute = {
  hostname: string
  reach: Reach
  signIn: SignIn
  /** `module`: its own default. `site`: site.json's legacy switch. `network`: network.json. */
  reachSource: string
  signInSource: string
  allows: { ownLogin: boolean; boxLogin: boolean; allowPublic: boolean }
}

export type Exit = {
  /** The vault entry that holds its config: a name, never the contents. */
  vault: string | null
  keyExpiry: string | null
  tenants: string[]
}

export type ExitRun = {
  app: string | null
  exit: string
  /** The exits this run may move to; one means it is pinned. */
  eligible: string[]
  source: string
  /** Per exit: what else restarts when this run moves there. */
  restartByExit: Record<string, string[]>
}

export type ForwardProxy = { allowed: string[]; selected: string | null }

export type NetworkEffective = {
  inbound: Record<string, InboundRoute>
  exits: Record<string, Exit>
  runs: Record<string, ExitRun>
  proxies: Record<string, ForwardProxy>
}

// Server › System › Who does what and Settings › Accounts: roles, their providers and
// dependents, and the accounts the box holds credentials for.

/** One need on a role or a module: who has it, and what it does without it. */
export type Need = {
  module: string
  need: string
  enabled: boolean
  /** `block`: it cannot stay on without it. `degrade`: it keeps running and loses what `reason` says. */
  missing: string
  reason: string
  /** The role the need names, when it names a role rather than a module. */
  via?: string
}

export type Role = {
  /** Every module that can fill it, on or off. */
  candidates: string[]
  provider: string | null
  /** A dependent that is on blocks without it: the role has no switch. */
  required: boolean
  consumers: Need[]
}

export type Provider = {
  name: string
  enabled: boolean
  provides: string[]
  required: boolean
  dependents: Need[]
  /** What stops with it, predicted from its manifest's provenance: never what an Apply restarted. */
  impact: { runs: string[]; units: string[] }
}

export type Roles = { roles: Record<string, Role>; modules: Record<string, Provider> }

export type Accounts = { accounts: Record<string, AccountUse> }

// The module pages: one module and one tab per request.

/** What one boards request answers: the module it is for, and its resolved tab's data — or `off`: every nix module behind the tab is switched off, and the page draws the switch instead. */
export type ModulePayload = {
  kind: string
  data: { tab: string }
  off?: true
  /** The modules whose pages ran: the browser draws those alone. */
  pages?: string[]
}

/** A setting's value as the manifest types it (`boolean`, `integer`, `string`, `enum`, `stringList`, `duration`). */
export type SettingValue = string | number | boolean | string[] | null

/** What a generic page shows (nix/lib/manifest/faces.nix `subject`). */
export type ModuleSubject = {
  name: string
  icon: string
  runs: string[]
  services: { name: string; host: string; healthPath: string | null }[]
  units: string[]
  /** A setting's value on this host; null for a path or a reference, never sent. */
  settings: Record<string, { label: string; type: string; value: SettingValue }>
  setup: string[]
}

/** A generic page, as the controller answers it (module_page.rs). */
export type ModulePage = {
  module: string
  /** False for a module switched off: the page offers its switch, and no action. */
  enabled: boolean
  subject: ModuleSubject
  /** Its named actions, by name and label, on a module that is on. */
  actions: { name: string; label: string }[]
}

/** What a named action would do, and the binding its click must bring back. */
export type ActionPreview = {
  module: string
  action: string
  label: string
  confirm: string
  binding: string
}

/** How a santree grant ended. */
export type SantreeGrant = { ok: true; already: boolean } | { ok: false; reason: string }

// Devices › What each does: what each machine may offer, what it refuses itself, and
// which machine serves each model alias.

export type FeatureDef = {
  id: string
  label: string
  /** `machine`: set per machine, over the fleet's default. `box`: a module. */
  scope: 'machine' | 'box'
  /** The policy key (`providers.lemonade.offer` is the provider's offer). */
  key: string | null
  default: boolean | null
  module: string | null
  /** A box feature: whether its module runs. */
  enabled: boolean | null
  /** The machine's allow entries the feature needs. */
  entries: string[]
}

export type MachineFeature = {
  /** What this machine's policy says; null is the fleet's default. */
  override: boolean | null
  effective: boolean
  /** The machine's own config refuses what the feature needs. */
  refused: boolean
}

export type FeatureMachine = {
  id: string
  name: string
  os: string
  connected: boolean
  lastSeen: string | null
  allow: {
    entries: string[] | null
    unknown: string[]
    policy_refused: string[]
    commands_refused: Json[]
  } | null
  features: Record<string, MachineFeature>
  /** Its policy's providers, for a patch of one of them. */
  providers: Record<string, { [k: string]: Json }>
  /** And its integrations, for the same. */
  integrations: Record<string, boolean>
}

/** A JSON value, as the controller sends it. */
export type Json = string | number | boolean | null | Json[] | { [k: string]: Json }

export type Target = { machine: string; kind: string; model: string }

export type Offer = Target & {
  /** Model hosting is on there (the provider is offered). */
  offered: boolean
  /** The plan would offer this model under the alias. */
  offer: boolean
  downloaded: boolean
  reachable: boolean
  reportedAt: string | null
  /** The machine's own settings refuse providers. */
  refused: boolean
}

export type AliasView = {
  alias: string
  /**
   * What an assignment names: the stored binding's revision in
   * site/nodes.json, 0 when the file holds none for the alias.
   */
  revision: number
  /** The stored binding (site/nodes.json), if one; machine null once withdrawn. */
  binding: NodesBinding | null
  /** The stored binding is not the one the running generation was built with. */
  pending: boolean
  chosen: Target | null
  active: { target: Target | null; upstream: string } | null
  conflict: string | null
  offers: Offer[]
  /** The computers that may answer, the first one first. */
  computers: Answerer[]
  /** How the last request went; null: none since the home started. */
  last: LastAnswer | null
}

export type Answerer = Target & {
  /** Why it cannot answer now; null when it can. */
  not: string | null
  /** How its wake-up call goes, if it was called. */
  waking: string | null
}

export type LastAnswer = {
  at: string
  /** null: an outside service, or nobody. */
  machine: string | null
  by: string | null
  model: string | null
  why: string
  /** Those that could not answer. */
  others: { machine: string; name: string; why: string }[]
  end: 'answering' | 'whole' | 'cut' | 'left' | 'nobody'
}

export type GatewaySync = {
  at: number
  created: string[]
  updated: string[]
  deleted: string[]
  kept: string[]
  skipped: { alias: string; why: string }[]
  error: string | null
}

export type Placement = {
  features: FeatureDef[]
  machines: FeatureMachine[]
  gateway: {
    module: string
    enabled: boolean
    configured: boolean
    error: string | null
    lastSync: GatewaySync | null
    /** A name can have several computers, and the two switches. */
    chooses: boolean
  }
  /** The outside models a name can fall back to. */
  outside: string[]
  aliases: AliasView[]
  /** What the box holds of each integration, on or off. */
  kept: { id: string; name: string; rows: number }[]
}

export type PlacementAnswer =
  | { ok: true; already?: boolean }
  | { ok: false; reason: string; incomplete?: boolean }

/** The request id the outcome will be reported under, or why the verb was not sent. */
export type ModelActionResult = Result<string>

export type TokenReplaceOutcome = Result<{ id: string; zones: string[] }>

export type VercelTokenOutcome = Result<{ id: string; user: string }>

// The dots on a module page's sub-tab row. Their own read, not a field of the
// page's: the row renders before anything is fetched, and must not wait for
// the slowest upstream of the page.

/** Tab id → is its subject answering. `null` = nothing probes it. */
export type TabStatus = Record<string, boolean | null>

export type PlayerOutcome = { ok: true; player?: RosterPlayer } | { ok: false; reason: string }

export type AccountUse = {
  label: string
  /** The Settings tab where its credential is replaced. */
  settings: string | null
  /** The modules and stacks that use it. Never its value. */
  users: string[]
}

/** The fields of the site document an edit names. The controller checks each value. */
export type SiteEditFields = Partial<Record<SiteField, unknown>>
