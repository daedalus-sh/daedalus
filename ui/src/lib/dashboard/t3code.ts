import type { VersionGap } from './github'

export type T3ThreadState = 'running' | 'waiting' | 'idle'

export type T3Thread = {
  title: string
  project: string | null
  /** The server's own word for the last run: completed, failed, … */
  status: string
  state: T3ThreadState
  /** The runtime mode the thread was started in. */
  mode: string | null
  model: string | null
  updatedAt: string | null
  startedAt: string | null
  error: string | null
}

export type T3Project = {
  title: string
  workspaceRoot: string
  repository: string | null
  threads: number
}

export type T3Device = {
  label: string | null
  /** `bot` is a session the box minted for itself, not a person's device. */
  deviceType: string | null
  os: string | null
  browser: string | null
  method: string
  subject: string
  connected: boolean
  issuedAt: string | null
  lastConnectedAt: string | null
  expiresAt: string | null
  /** May operate a terminal: a shell on the server. */
  fullAccess: boolean
}

export type T3Counts = {
  projects: number
  threads: number
  archived: number
  running: number
  waiting: number
  failed: number
}

export type T3Status = {
  generatedAt: string
  /** The server answered its own descriptor. False: everything below is empty. */
  reachable: boolean
  /** The helper's read-only session could list projects and threads. */
  reader: boolean
  installedVersion: string
  server: {
    version: string
    environmentId: string | null
    label: string | null
    startedAt: string | null
  } | null
  counts: T3Counts
  projects: T3Project[]
  active: T3Thread[]
  recent: T3Thread[]
  devices: T3Device[]
  pendingPairings: number
}

export type T3Reading = {
  /** The last document the helper wrote. Null when there is none to read. */
  status: T3Status | null
  /** Older than STALE_MS: the status timer stopped. */
  stale: boolean
  /** Why the document could not be read: malformed, or another schema version. */
  error: string | null
}

export type T3CodeData = {
  /** The server's own page. A link only: it is behind the sign-in gate. */
  url: string
  /** The build the host installed, as nix names it. */
  installed: string | null
  reading: T3Reading
  gap: VersionGap
  /** What a restart ends, by this reading; the confirm asks again as it arms. */
  restartConfirm: string
  /** The workspace roots kept out of T3 Code (site.json `modules.hiddenProjects.t3code`). */
  hidden: {
    committed: string[]
    desired: string[]
  }
}
