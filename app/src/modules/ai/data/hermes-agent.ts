import type { AppResources } from '../../../lib/apps/metrics'
import type { VersionGap } from '../../../lib/dashboard/github'
import type { ImageFreshness, RunningVersion } from '../../../lib/dashboard/images'
import type { LitellmData } from './litellm'

/** What the gateway's key table says this caller may reach. Never the key itself. */
type KeyPolicy = {
  /** Model names the key is limited to. Empty means the key is not restricted. */
  models: string[]
  /** MCP servers the key is granted. */
  mcpServers: string[]
  rpmLimit: number | null
  tpmLimit: number | null
  maxBudget: number | null
  /** Seconds since the gateway last saw the key used. */
  lastActiveAgo: number | null
}

export type HermesAgentData = {
  /** `https://<hostname>` from the publishing export; null when it publishes none. */
  url: string | null
  version: string | null
  running: RunningVersion
  gap: VersionGap
  freshness: ImageFreshness | null
  /** The digest pin, from the images export. Null for a container with no digest pin. */
  pin: {
    image: string
    tag: string
    digest: string
    updatable: boolean
  } | null
  /** container_up. Null when Prometheus does not know the container. */
  containerUp: boolean | null
  /** gatus' last answer for the probe of this name. */
  healthy: boolean | null
  resources: AppResources
  gateway: {
    configured: boolean
    /** The days the ledger window spans. */
    days: number
    /** This caller's row in the ledger; null when its key made no request in the window. */
    caller: LitellmData['callers'][number] | null
    key: KeyPolicy | null
  }
  /** The OIDC client the box declares for it, from the sso export. */
  sso: {
    id: string
    displayName: string
  } | null
  /** The scheduled checks the box registers for it, with the host's last run of each. */
  jobs: {
    unit: string
    email: boolean
    slug: string | null
    lastRunAgo: number | null
    result: string | null
    exitStatus: number | null
    nextIn: number | null
  }[]
}
