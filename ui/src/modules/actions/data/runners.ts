import type { RunnersReport } from '../../../host/controller/generated'
import type { Access } from './github'
import type { RunnerOs } from './parse'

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
  runners: {
    name: string
    os: string
    status: string
    busy: boolean
    labels: string[]
  }[]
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
  job: {
    name: string
    url: string | null
    conclusion: string | null
  } | null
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
  month: {
    jobs: number
    minutes: number
    longest: {
      name: string
      minutes: number
    } | null
  }
  pass: {
    at: string | null
    notes: string[]
  }
}

export type RunnersData = {
  here: RunnersHere
  machines: MachineRunner[]
  /** GitHub's own list, per repository, with how it was (or was not) read. */
  registered: RegisteredRunners[]
  /** Whether any repository answered the runners endpoint as the App. */
  canListRunners: boolean
  demand: {
    os: RunnerOs
    jobs: number
    minutes: number
    workflows: number
  }[]
  selfHostedInFiles: number
}
