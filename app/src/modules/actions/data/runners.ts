import type { Ctx } from '../../../core/ctx'
import type { RunnersReport } from '../../../host/controller/generated'
import { arrayOf, bool, num, obj, optional, str } from '../../../lib/contract/decode'
import { listNodes } from '../../../lib/repo/nodes'
import { collect, type RepoActions } from './collect'
import { type Access, ghRead } from './github'
import { type RunnerOs, runsOnOf } from './parse'
import { assembleWorkflows } from './workflows'

// The Runners tab: the machines on this network as the runners they could
// be, against the images the workflows ask for.
//
// Which machines exist (this box and every approved node, with their OS and
// architecture), how many jobs a month ask for each OS on GitHub's machines,
// and `here`: the runners the box starts on the machines switched on for it
// (core/runners/): the queue, the runners going and gone, what each machine
// says of its own, and what the last pass could not do.

type MachineRunner = {
  id: string
  name: string
  os: RunnerOs
  arch: string
  /** The box itself, as opposed to a node. */
  box: boolean
  /** Null for a node while the controller cannot be asked. */
  online: boolean | null
  agentVersion: string | null
  lastSeenAgo: number | null
  /** What a runner on it would advertise. */
  labels: string[]
  /** Jobs in the window that asked GitHub for this OS. */
  demand: number
  /** Wall minutes those jobs ran, rounded up per job, before any multiplier. */
  minutes: number
}

type RegisteredRunners = {
  repo: string
  url: string
  access: Access
  runners: { name: string; os: string; status: string; busy: boolean; labels: string[] }[]
}

/** A machine switched on for runners, as it reports itself. */
type RunnerMachine = {
  id: string
  name: string
  connected: boolean | null
  labels: string[]
  parallel: number
  /** The machine's own document; null until it has sent one. */
  report: RunnersReport | null
}

type QueuedJob = {
  id: number
  repo: string
  name: string
  workflow: string | null
  labels: string[]
  waitingSecs: number
  url: string | null
  /** Why no runner is started for it, when none is. */
  held: string | null
}

type RunnerRun = {
  name: string
  machine: string
  repo: string
  state: 'starting' | 'up' | 'ended'
  /** The job it took, once GitHub named it. */
  job: { name: string; url: string | null; conclusion: string | null } | null
  outcome: string | null
  /** What the machine says of it while it goes: the step, and what its processes use. */
  step: string | null
  cpuPercent: number | null
  memoryBytes: number | null
  version: string | null
  startedAgo: number
  /** Seconds it existed, once ended. */
  lasted: number | null
}

export type RunnersHere = {
  /** Whether the host can register a runner: the GitHub App exists and its verb is in the running system. */
  configured: boolean
  machines: RunnerMachine[]
  queue: QueuedJob[]
  runs: RunnerRun[]
  month: { jobs: number; minutes: number; longest: { name: string; minutes: number } | null }
  pass: { at: string | null; notes: string[] }
}

export type RunnersData = {
  here: RunnersHere
  machines: MachineRunner[]
  /** GitHub's own list, per repository, with how it was (or was not) read. */
  registered: RegisteredRunners[]
  /** Whether any repository answered the runners endpoint as the App. */
  canListRunners: boolean
  demand: { os: RunnerOs; jobs: number; minutes: number; workflows: number }[]
  selfHostedInFiles: number
}

const runnersDecoder = obj({
  total_count: num,
  runners: arrayOf(
    obj({
      name: str,
      os: str,
      status: str,
      busy: optional(bool, false),
      labels: optional(arrayOf(obj({ name: str })), []),
    }),
  ),
})

const archLabel = (arch: string): string =>
  /aarch64|arm64/i.test(arch) ? 'ARM64' : /x86_64|amd64|x64/i.test(arch) ? 'X64' : arch

function osOf(s: string): RunnerOs {
  const l = s.toLowerCase()
  return l.includes('windows')
    ? 'windows'
    : l.includes('mac') || l.includes('darwin')
      ? 'macos'
      : l.includes('linux')
        ? 'linux'
        : 'unknown'
}

/** Jobs and minutes in the window by the OS they asked GitHub for. */
function demandOf(
  repos: RepoActions[],
  now: number,
): Record<RunnerOs, { jobs: number; minutes: number }> {
  const d: Record<RunnerOs, { jobs: number; minutes: number }> = {
    linux: { jobs: 0, minutes: 0 },
    windows: { jobs: 0, minutes: 0 },
    macos: { jobs: 0, minutes: 0 },
    unknown: { jobs: 0, minutes: 0 },
  }
  for (const r of repos) {
    for (const js of r.jobs.values()) {
      for (const j of js) {
        const on = runsOnOf(j.labels)
        if (!on.hosted || j.startedAt === null) continue
        const end = j.completedAt === null ? now : Date.parse(j.completedAt)
        const minutes = Math.ceil(Math.max(0, end - Date.parse(j.startedAt)) / 60_000)
        d[on.os].jobs++
        d[on.os].minutes += minutes
      }
    }
  }
  return d
}

const DAY_MS = 24 * 60 * 60_000

/** The runners the box runs on its machines (core/runners/). */
async function loadHere(ctx: Ctx, now: number): Promise<RunnersHere> {
  const [
    { runnersConfigured },
    repo,
    { allNodeRows },
    { netNameOf },
    { machineLabels, parallelOf },
    { lastPass },
  ] = await Promise.all([
    import('../../../host/runners/github'),
    import('../../../lib/repo/runners'),
    import('../../../lib/repo/nodes'),
    import('../../../lib/nodes-file'),
    import('../../../lib/runners'),
    import('../../../core/runners/dispatch'),
  ])
  const [rows, queued, runs, jobs] = await Promise.all([
    allNodeRows().catch(() => []),
    repo.queuedJobs().catch(() => []),
    repo.recentRunners(30).catch(() => []),
    repo.jobsSince(new Date(now - 30 * DAY_MS)).catch(() => []),
  ])
  const on = rows.filter((n) => n.state === 'approved' && n.policy.runners === true)
  const nameOf = new Map(rows.map((n) => [n.id, n.policy.displayName?.trim() || n.hostname]))
  const machines = await Promise.all(
    on.map(async (n): Promise<RunnerMachine> => {
      const base = {
        id: n.id,
        name: nameOf.get(n.id) ?? n.hostname,
        labels: machineLabels({ os: n.os, arch: n.arch, netName: netNameOf(n) }),
        parallel: parallelOf(n.policy.runnersParallel),
      }
      try {
        const doc = await ctx.controller.call('nodes.runners', { id: n.id })
        return { ...base, connected: doc.connected, report: doc.runners }
      } catch {
        return { ...base, connected: null, report: null }
      }
    }),
  )
  const jobById = new Map(jobs.map((j) => [j.id, j]))
  // What each machine says of the runs going on it now.
  const liveOf = new Map(
    machines.flatMap((m) => (m.report?.runs ?? []).map((x) => [x.name, x] as const)),
  )
  const ours = new Set(runs.map((r) => r.name))
  // What ran here: a completed job one of this box's runners took.
  const taken = jobs.filter(
    (j) =>
      j.status === 'completed' &&
      j.runnerName !== null &&
      (ours.has(j.runnerName) || j.runnerName.startsWith('dae-')) &&
      j.startedAt !== null &&
      j.completedAt !== null,
  )
  const minutesOf = (j: (typeof taken)[number]): number =>
    Math.ceil(Math.max(0, (j.completedAt?.getTime() ?? 0) - (j.startedAt?.getTime() ?? 0)) / 60_000)
  const longest = taken.reduce<{ name: string; minutes: number } | null>((best, j) => {
    const minutes = minutesOf(j)
    return best === null || minutes > best.minutes
      ? { name: `${j.repo} · ${j.name}`, minutes }
      : best
  }, null)
  return {
    configured: runnersConfigured(ctx),
    machines,
    queue: queued.map((j) => ({
      id: j.id,
      repo: j.repo,
      name: j.name,
      workflow: j.workflow,
      labels: j.labels,
      waitingSecs: Math.max(0, (now - j.queuedAt.getTime()) / 1000),
      url: j.htmlUrl,
      held: j.trusted === false ? (j.trustNote ?? 'its run is not trusted') : null,
    })),
    runs: runs.map((r) => {
      const job = r.jobId === null ? undefined : jobById.get(r.jobId)
      return {
        name: r.name,
        machine: nameOf.get(r.nodeId) ?? r.nodeId,
        repo: r.repo,
        state: r.state,
        job:
          job === undefined
            ? null
            : { name: job.name, url: job.htmlUrl, conclusion: job.conclusion },
        outcome: r.outcome,
        step: r.state === 'ended' ? null : (liveOf.get(r.name)?.step ?? null),
        cpuPercent: r.state === 'ended' ? null : (liveOf.get(r.name)?.cpu_percent ?? null),
        memoryBytes: r.state === 'ended' ? null : (liveOf.get(r.name)?.memory_bytes ?? null),
        version: r.version,
        startedAgo: (now - r.createdAt.getTime()) / 1000,
        lasted: r.endedAt === null ? null : (r.endedAt.getTime() - r.createdAt.getTime()) / 1000,
      }
    }),
    month: {
      jobs: taken.length,
      minutes: taken.reduce((s, j) => s + minutesOf(j), 0),
      longest,
    },
    pass: await passHere(lastPass),
  }
}

/** The last pass: the controller's once it owns the machines (wave 6.3.4). */
async function passHere(
  own: () => { at: string | null; notes: string[] },
): Promise<{ at: string | null; notes: string[] }> {
  const { machinesAtController, machinesWrite } = await import('../../../host/machines-door')
  if (!machinesAtController()) return own()
  const v = await machinesWrite('runner_notes', {}).catch(() => null)
  const r = v !== null && typeof v === 'object' ? (v as Record<string, unknown>) : {}
  return {
    at: typeof r.at === 'string' ? r.at : null,
    notes: Array.isArray(r.notes) ? r.notes.filter((n): n is string => typeof n === 'string') : [],
  }
}

// The controller's own system.info. A failed local read must never invent
// a Linux/x86 runner.
export async function runnerHost(ctx: Pick<Ctx, 'controller'>) {
  const info = await ctx.controller.call('system.info').catch(() => null)
  return {
    os: osOf(info?.os.os ?? ''),
    arch: info?.os.arch || 'unknown',
    name: info?.hostname || 'this box',
    online: info ? true : null,
    agentVersion: info?.version ?? null,
  }
}

export async function loadRunners(ctx: Ctx): Promise<RunnersData> {
  const now = Date.now()
  const [repos, nodes, host, here] = await Promise.all([
    collect(ctx, now),
    listNodes(ctx).catch(() => []),
    runnerHost(ctx),
    loadHere(ctx, now),
  ])
  const demand = demandOf(repos, now)
  const files = assembleWorkflows(repos).totals

  const osLabel = { linux: 'Linux', windows: 'Windows', macos: 'macOS', unknown: '' }[host.os]
  const machines: MachineRunner[] = [
    {
      id: 'box',
      ...host,
      box: true,
      lastSeenAgo: null,
      labels:
        osLabel && host.arch !== 'unknown' ? ['self-hosted', osLabel, archLabel(host.arch)] : [],
      demand: demand[host.os].jobs,
      minutes: demand[host.os].minutes,
    },
    ...nodes
      // A phone builds nothing.
      .filter((n) => n.state === 'approved' && !n.light)
      .map((n) => {
        const os = osOf(n.os)
        return {
          id: n.id,
          name: n.name,
          os,
          arch: n.arch,
          box: false,
          online: n.connected,
          agentVersion: n.agentVersion,
          lastSeenAgo: n.lastSeenAgo,
          labels: [
            'self-hosted',
            os === 'macos' ? 'macOS' : os === 'windows' ? 'Windows' : n.os,
            archLabel(n.arch),
          ],
          demand: demand[os].jobs,
          minutes: demand[os].minutes,
        }
      }),
  ]

  const reader = await ctx.github.actions()
  const registered: RegisteredRunners[] = await Promise.all(
    repos.map(async (r) => {
      const a = await ghRead(
        reader,
        `/repos/${r.repo.fullName}/actions/runners?per_page=100`,
        runnersDecoder,
      )
      return {
        repo: r.repo.short,
        url: r.repo.url,
        access: a.access,
        runners: (a.value?.runners ?? []).map((x) => ({
          name: x.name,
          os: x.os,
          status: x.status,
          busy: x.busy,
          labels: x.labels.map((l) => l.name),
        })),
      }
    }),
  )

  await reader.check()
  return {
    here,
    machines,
    registered,
    canListRunners: registered.some((r) => r.access === 'app'),
    demand: (['linux', 'windows', 'macos'] as const).map((os) => ({
      os,
      jobs: demand[os].jobs,
      minutes: demand[os].minutes,
      workflows: files.images[os],
    })),
    selfHostedInFiles: files.selfHosted,
  }
}
