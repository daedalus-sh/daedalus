import { describe, expect, it } from 'vitest'
import {
  heldRepos,
  judgeRun,
  labelsCover,
  machineLabels,
  parallelOf,
  pickRunnerAsset,
  plan,
  RUNNER_RELEASES,
  runnerName,
  storedPin,
  wantsSelfHosted,
} from './runners'

const SHA = 'a'.repeat(64)
const asset = (
  name: string,
  over: Partial<{ size: number; digest: string | null; url: string }>,
) => ({
  name,
  size: 90_000_000,
  digest: `sha256:${SHA}`,
  url: `${RUNNER_RELEASES}v2.330.0/${name}`,
  ...over,
})
const MAC = 'actions-runner-osx-arm64-2.330.0.tar.gz'

describe('pickRunnerAsset', () => {
  it('picks the archive for the machine, with its size and digest', () => {
    const r = pickRunnerAsset(
      {
        tag: 'v2.330.0',
        assets: [asset('actions-runner-linux-x64-2.330.0.tar.gz', {}), asset(MAC, {})],
      },
      'macos',
      'aarch64',
    )
    expect(r).toEqual({
      ok: true,
      value: {
        version: 'v2.330.0',
        url: `${RUNNER_RELEASES}v2.330.0/${MAC}`,
        size: 90_000_000,
        sha256: SHA,
      },
    })
    expect(r.ok && storedPin(r.value)).toEqual(r.ok && r.value)
  })

  it('refuses an archive without a digest, from another address, or of no size', () => {
    const pick = (over: Parameters<typeof asset>[1]) =>
      pickRunnerAsset({ tag: 'v2.330.0', assets: [asset(MAC, over)] }, 'macos', 'arm64').ok
    expect(pick({ digest: null })).toBe(false)
    expect(pick({ url: `https://example.com/${MAC}` })).toBe(false)
    expect(pick({ size: 0 })).toBe(false)
  })

  it('refuses a tag that is not a release, and a machine GitHub has no runner for', () => {
    expect(pickRunnerAsset({ tag: 'latest', assets: [] }, 'macos', 'arm64').ok).toBe(false)
    expect(pickRunnerAsset({ tag: 'v2.330.0', assets: [] }, 'ios', 'arm64').ok).toBe(false)
    expect(pickRunnerAsset({ tag: 'v2.330.0', assets: [] }, 'macos', 'riscv64').ok).toBe(false)
  })
})

describe('labels', () => {
  it('gives a machine GitHub’s three and its own name', () => {
    expect(machineLabels({ os: 'macos', arch: 'aarch64', netName: 'mbp' })).toEqual([
      'self-hosted',
      'macOS',
      'ARM64',
      'mbp',
    ])
    expect(machineLabels({ os: 'ios', arch: 'arm64', netName: 'phone' })).toEqual([])
  })

  it('matches as GitHub does: every label of the job, whatever the case', () => {
    const mac = ['self-hosted', 'macOS', 'ARM64', 'mbp']
    expect(labelsCover(mac, ['self-hosted', 'macos'])).toBe(true)
    expect(labelsCover(mac, ['self-hosted', 'linux'])).toBe(false)
    expect(labelsCover(mac, [])).toBe(false)
    expect(wantsSelfHosted(['Self-Hosted', 'macOS'])).toBe(true)
    expect(wantsSelfHosted(['macos-15'])).toBe(false)
  })

  it('holds the parallel count to the agent’s bounds', () => {
    expect([undefined, 0, 2, 9, 1.5].map(parallelOf)).toEqual([1, 1, 2, 4, 1])
  })

  it('names a runner after its machine', () => {
    expect(runnerName('MacBook Pro.de_Santiago', '0a1b2c3d')).toBe(
      'dae-macbook-pro-de-santiago-0a1b2c3d',
    )
    expect(runnerName('', '0a1b2c3d')).toBe('dae-machine-0a1b2c3d')
  })
})

describe('plan', () => {
  const mac = { nodeId: 'mac', labels: ['self-hosted', 'macOS', 'ARM64'], free: 1 }
  const job = (id: number, repo = 'santree', labels = ['self-hosted', 'macOS']) => ({
    id,
    repo,
    labels,
  })

  it('starts one runner per free slot, oldest job first', () => {
    expect(plan([job(1), job(2)], [], [mac])).toEqual([
      { jobId: 1, repo: 'santree', nodeId: 'mac', labels: mac.labels },
    ])
  })

  it('starts nothing for a job a waiting runner of its repository covers', () => {
    const idle = [{ name: 'dae-mac-1', repo: 'santree', labels: mac.labels }]
    expect(plan([job(1, 'SanTree')], idle, [mac])).toEqual([])
    // One waiting runner covers one job, and only of its own repository.
    expect(plan([job(1), job(2)], idle, [mac]).map((a) => a.jobId)).toEqual([2])
    expect(plan([job(1, 'iris')], idle, [mac]).map((a) => a.repo)).toEqual(['iris'])
  })

  it('leaves a job no machine carries the labels for', () => {
    expect(plan([job(1, 'santree', ['self-hosted', 'linux']), job(2)], [], [mac])).toEqual([
      { jobId: 2, repo: 'santree', nodeId: 'mac', labels: mac.labels },
    ])
  })
})

describe('judgeRun', () => {
  const run = (event: string, head: number | null = 1) => ({
    event,
    repositoryId: 1,
    headRepositoryId: head,
  })

  it('trusts what only someone with write access can start', () => {
    for (const event of ['push', 'workflow_dispatch', 'schedule', 'release']) {
      expect(judgeRun(run(event)).trusted, event).toBe(true)
    }
  })

  it('refuses a pull request, whatever its kind, and any code from a fork', () => {
    for (const event of ['pull_request', 'pull_request_target', 'issue_comment', 'workflow_run']) {
      expect(judgeRun(run(event)).trusted, event).toBe(false)
    }
    expect(judgeRun(run('push', 2)).trusted).toBe(false)
    expect(judgeRun(run('push', null)).trusted).toBe(false)
  })

  it('holds a repository while a job not known to be trusted waits there', () => {
    expect([
      ...heldRepos([
        { repo: 'santree', trusted: true },
        { repo: 'IRIS', trusted: null },
        { repo: 'hermes', trusted: false },
      ]),
    ]).toEqual(['iris', 'hermes'])
  })
})
