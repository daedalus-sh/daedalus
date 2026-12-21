import { controllerFills } from '../../../core/bridge'
import type { Ctx } from '../../../core/ctx'
import { imagePins } from '../../../host/contract/domains/images'
import { type MonitoredJob, monitoredJobsList } from '../../../host/contract/domains/jobs'
import { declaredSsoClients } from '../../../host/contract/domains/sso'
import { type AppResources, NO_RESOURCES } from '../../../lib/apps/metrics'
import { pendingGap } from '../../../lib/dashboard/feed-gap'
import type { VersionGap } from '../../../lib/dashboard/github'
import { hostFacts } from '../../../lib/dashboard/host-facts'
import {
  type ImageFreshness,
  imageFreshness,
  imageVersion,
  type RunningVersion,
} from '../../../lib/dashboard/images'
import type { LitellmData } from './litellm'

// The Hermes Agent tab: one agent container, read from every side the box
// already measures. Nothing here talks to the agent itself — it has no
// dashboard API worth reading and its own page is one click away — so every
// board is a join of things published elsewhere: gatus, the container
// exporter, Loki, the gateway's ledger and key table, the images and jobs
// exports, and GitHub's release list.

/** The id every export, probe, log stream and gateway key alias of this stack shares. */
const ID = 'hermes-agent'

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
  pin: { image: string; tag: string; digest: string; updatable: boolean } | null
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
  sso: { id: string; displayName: string } | null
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

export async function loadHermesAgent(ctx: Ctx): Promise<HermesAgentData> {
  // Liveness, the probe, resources and the caller's traffic are the
  // controller's to fill (`ai.hermes-agent.metrics`).
  // The gateway card (the agent's ledger row and its key's policy) is the
  // controller's too (`ai.hermes-agent.gateway`, the modules reader with the
  // gateway's key): it fills what an unanswered read leaves. 6.1.6 removed
  // the app's reads.
  const [running, freshness, pins, sso, registry, facts, web] = await Promise.all([
    imageVersion(ID),
    imageFreshness(ID),
    imagePins(),
    declaredSsoClients(),
    monitoredJobsList(),
    hostFacts(),
    publishedUrl(ctx),
  ])

  // The release gap is the controller's feed reader's
  // (`ai.hermes-agent.feeds`, lib/dashboard/feed-gap.ts).
  const gap = pendingGap(running.version)

  const pin = pins[ID]
  const mine = registry.filter((j: MonitoredJob) => j.unit.startsWith(ID))
  const now = Date.now() / 1000
  const runs = new Map(
    facts.jobs.flatMap((r) => [
      [r.timer.replace(/\.timer$/, ''), r] as const,
      ...(r.service === null ? [] : ([[r.service.replace(/\.service$/, ''), r]] as const)),
    ]),
  )

  return {
    ...controllerFills({
      metricsState: 'pending',
      callerKeys: [],
    }),
    url: web,
    version: running.version,
    running,
    gap,
    freshness,
    pin:
      pin === undefined
        ? null
        : { image: pin.image, tag: pin.tag, digest: pin.digest, updatable: pin.updatable },
    containerUp: null,
    healthy: null,
    resources: NO_RESOURCES,
    gateway: {
      configured: ctx.gateway !== null,
      days: 0,
      caller: null,
      key: null,
    },
    sso: sso.clients.find((c) => c.id === ID) ?? null,
    jobs: mine.map((j) => {
      const run = runs.get(j.unit)
      const lastAt = run?.lastAt ?? null
      return {
        unit: j.unit,
        email: j.email,
        slug: j.slug,
        lastRunAgo: lastAt === null ? null : now - lastAt,
        result: lastAt === null ? null : (run?.result ?? null),
        exitStatus: lastAt === null ? null : (run?.exitStatus ?? null),
        nextIn: run?.nextAt == null ? null : run.nextAt - now,
      }
    }),
  }
}

async function publishedUrl(ctx: Ctx): Promise<string | null> {
  const { publishingFacts } = await import('../../../host/contract/domains/publishing')
  const app = (await publishingFacts()).webApps[ID]
  return app === undefined ? null : ctx.hosts.base(ID)
}
