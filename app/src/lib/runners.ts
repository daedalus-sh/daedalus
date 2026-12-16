import type { ProviderPin } from '../host/controller/generated'
import type { Result } from './result'

// GitHub Actions runners on the operator's machines, the pure half: which
// release of GitHub's runner a machine holds, the labels a machine answers
// to, which queued job a machine can take, and a runner's name. The agent
// runs the runner (agent/README.md "GitHub runners"); core/runners/ decides
// when; the host registers it (nix/stacks/daedalus/host/runner-github.sh).

export const RUNNER_REPO = 'actions/runner'
export const RUNNER_RELEASES = `https://github.com/${RUNNER_REPO}/releases/download/`
/** The agent's MAX_ARCHIVE: 1 GiB. */
const MAX_ARCHIVE = 2 ** 30
/** The agent's MAX_PARALLEL_RUNNERS. */
export const MAX_PARALLEL = 4

const RUNNER_TAG = /^v(\d+\.\d+\.\d+)$/

/** A machine as GitHub's runner names it: its archive's OS and processor, and the labels a job asks for. */
type Target = { asset: string; ext: string; labels: [string, string] }

/** The agent's `os` and `arch` (its hello) as GitHub's runner spells them, or why it has none. */
function target(os: string, arch: string): Result<Target> {
  const cpu =
    arch === 'aarch64' || arch === 'arm64'
      ? { asset: 'arm64', label: 'ARM64' }
      : arch === 'x86_64' || arch === 'amd64'
        ? { asset: 'x64', label: 'X64' }
        : null
  if (cpu === null) return { ok: false, reason: `GitHub publishes no runner for ${arch}` }
  if (os === 'macos') {
    return {
      ok: true,
      value: { asset: `osx-${cpu.asset}`, ext: 'tar.gz', labels: ['macOS', cpu.label] },
    }
  }
  if (os === 'linux') {
    return {
      ok: true,
      value: { asset: `linux-${cpu.asset}`, ext: 'tar.gz', labels: ['Linux', cpu.label] },
    }
  }
  if (os === 'windows') {
    return {
      ok: true,
      value: { asset: `win-${cpu.asset}`, ext: 'zip', labels: ['Windows', cpu.label] },
    }
  }
  return { ok: false, reason: `GitHub publishes no runner for ${os}` }
}

export type RunnerRelease = {
  tag: string
  assets: { name: string; size: number; digest: string | null; url: string }[]
}

/**
 * The pin for `release` on a machine: the archive for its OS and processor,
 * with the size and SHA-256 GitHub publishes for it. The agent keeps the
 * archive only at both (agent node/runners/model.rs `check_pin`), so an
 * asset without a digest is refused rather than run unchecked.
 */
export function pickRunnerAsset(
  release: RunnerRelease,
  os: string,
  arch: string,
): Result<ProviderPin> {
  const version = RUNNER_TAG.exec(release.tag)?.[1]
  if (version === undefined) return { ok: false, reason: `${release.tag} is not a release tag` }
  const t = target(os, arch)
  if (!t.ok) return t
  const name = `actions-runner-${t.value.asset}-${version}.${t.value.ext}`
  const asset = release.assets.find((a) => a.name === name)
  if (asset === undefined) return { ok: false, reason: `${release.tag} has no ${name}` }
  const sha256 = /^sha256:([0-9a-f]{64})$/i.exec(asset.digest ?? '')?.[1]?.toLowerCase()
  if (sha256 === undefined) {
    return { ok: false, reason: `${name} carries no SHA-256 digest, so it is not run` }
  }
  if (asset.url !== `${RUNNER_RELEASES}${release.tag}/${name}`) {
    return { ok: false, reason: `${name} is not served from the release's own address` }
  }
  if (!Number.isInteger(asset.size) || asset.size <= 0 || asset.size > MAX_ARCHIVE) {
    return { ok: false, reason: `${name} is not a runner archive's size` }
  }
  return { ok: true, value: { version: release.tag, url: asset.url, size: asset.size, sha256 } }
}

/** A stored pin read back: the shape `pickRunnerAsset` writes, or undefined. */
export function storedPin(v: unknown): ProviderPin | undefined {
  if (typeof v !== 'object' || v === null) return undefined
  const { version, url, size, sha256 } = v as Record<string, unknown>
  if (
    typeof version !== 'string' ||
    !RUNNER_TAG.test(version) ||
    typeof url !== 'string' ||
    !url.startsWith(`${RUNNER_RELEASES}${version}/actions-runner-`) ||
    typeof size !== 'number' ||
    typeof sha256 !== 'string' ||
    !/^[0-9a-f]{64}$/.test(sha256)
  ) {
    return undefined
  }
  return { version, url, size, sha256 }
}

/** How many runners a machine may run at once: the policy's number, held to the agent's bounds. */
export function parallelOf(n: number | undefined): number {
  if (n === undefined || !Number.isInteger(n)) return 1
  return Math.min(MAX_PARALLEL, Math.max(1, n))
}

// ── labels ─────────────────────────────────────────────────────────────────

/** The label every job that wants one of these machines carries. */
export const SELF_HOSTED = 'self-hosted'

/**
 * The labels a machine's runners register with: GitHub's own three for a
 * self-hosted runner (`self-hosted`, the OS, the processor) and the
 * machine's network name, so a job can ask for one machine. Empty when
 * GitHub's runner does not run there.
 */
export function machineLabels(m: { os: string; arch: string; netName: string }): string[] {
  const t = target(m.os, m.arch)
  if (!t.ok) return []
  return [SELF_HOSTED, ...t.value.labels, ...(m.netName === '' ? [] : [m.netName])]
}

/** Whether a job asks for a self-hosted runner at all; GitHub's own (`macos-15`) are not ours. */
export function wantsSelfHosted(jobLabels: readonly string[]): boolean {
  return jobLabels.some((l) => l.toLowerCase() === SELF_HOSTED)
}

/** GitHub's rule: a runner takes a job when it carries every label the job names, whatever the case. */
export function labelsCover(runner: readonly string[], job: readonly string[]): boolean {
  const have = new Set(runner.map((l) => l.toLowerCase()))
  return job.length > 0 && job.every((l) => have.has(l.toLowerCase()))
}

/** A label as the host's verb takes one. */
const LABEL = /^[A-Za-z0-9._-]{1,64}$/
export const isLabel = (l: string): boolean => LABEL.test(l)

// ── whose code ─────────────────────────────────────────────────────────────

/**
 * What starts a run only someone with write access to the repository can
 * cause. A pull request's run is not among them: on a public repository
 * anyone may open one, and its job would run as the operator.
 */
export const TRUSTED_EVENTS = ['push', 'workflow_dispatch', 'schedule', 'release'] as const

/** A workflow run as GitHub's API gives it, the fields that say whose code it is. */
export type RunFacts = { event: string; repositoryId: number; headRepositoryId: number | null }

/**
 * Whether a run's jobs may have a runner on the operator's machines: started
 * by one of `TRUSTED_EVENTS`, from the repository's own code and never a
 * fork's. The host's verb asks the same of the run before it registers
 * anything (nix/stacks/daedalus/host/runner-github.sh).
 */
export function judgeRun(run: RunFacts): { trusted: boolean; note: string | null } {
  if (run.headRepositoryId !== run.repositoryId) {
    return { trusted: false, note: 'its code comes from a fork' }
  }
  if (!(TRUSTED_EVENTS as readonly string[]).includes(run.event)) {
    return { trusted: false, note: `started by ${run.event.slice(0, 40)}, not by a push` }
  }
  return { trusted: true, note: null }
}

// ── names ──────────────────────────────────────────────────────────────────

/**
 * A runner's name: `dae-<machine>-<8 hex>`. What GitHub lists it as, and the
 * directory and launchd job the agent gives it, so it is held to the agent's
 * rule (agent node/runners/model.rs `check_name`). `suffix` is eight random
 * hex digits.
 */
export function runnerName(netName: string, suffix: string): string {
  const machine = netName
    .toLowerCase()
    .replace(/[^a-z0-9-]/g, '-')
    .replace(/-+/g, '-')
    .replace(/^-|-$/g, '')
    .slice(0, 40)
  return `dae-${machine === '' ? 'machine' : machine}-${suffix}`
}

// ── matching ───────────────────────────────────────────────────────────────

/** A machine that could start a runner now. */
export type Candidate = {
  nodeId: string
  labels: string[]
  /** Slots the policy gives it, less the runners it has going. */
  free: number
}

/** A runner that is up and has not taken a job. */
export type IdleRunner = { name: string; repo: string; labels: string[] }

export type QueuedJob = { id: number; repo: string; labels: string[] }

export type Assignment = { jobId: number; repo: string; nodeId: string; labels: string[] }

/**
 * The repositories no runner may start or wait on now: those with a queued
 * job that is not known to be trusted. A just-in-time runner takes any queued
 * job of its repository that its labels cover, so while a pull request's job
 * waits there, a runner started for a push could take it instead.
 */
export function heldRepos(
  queued: readonly { repo: string; trusted: boolean | null }[],
): Set<string> {
  return new Set(queued.filter((j) => j.trusted !== true).map((j) => j.repo.toLowerCase()))
}

/**
 * Which runners to start for the queue, oldest job first. A just-in-time
 * runner takes any queued job of its repository whose labels it covers, not
 * one job in particular, so this counts: a job already covered by an idle
 * runner of its repository starts nothing, and each idle runner covers one
 * job. A job no machine can take is left for the next pass. Machines are
 * taken in the order given, each up to its free slots.
 */
export function plan(
  queue: readonly QueuedJob[],
  idle: readonly IdleRunner[],
  machines: readonly Candidate[],
): Assignment[] {
  const spare = idle.map((r) => ({ ...r }))
  const free = new Map(machines.map((m) => [m.nodeId, m.free]))
  const out: Assignment[] = []
  for (const job of queue) {
    const covered = spare.findIndex(
      (r) => r.repo.toLowerCase() === job.repo.toLowerCase() && labelsCover(r.labels, job.labels),
    )
    if (covered !== -1) {
      spare.splice(covered, 1)
      continue
    }
    const machine = machines.find(
      (m) => (free.get(m.nodeId) ?? 0) > 0 && labelsCover(m.labels, job.labels),
    )
    if (machine === undefined) continue
    free.set(machine.nodeId, (free.get(machine.nodeId) ?? 0) - 1)
    out.push({ jobId: job.id, repo: job.repo, nodeId: machine.nodeId, labels: machine.labels })
  }
  return out
}
