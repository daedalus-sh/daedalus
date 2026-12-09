import { describe, expect, it } from 'vitest'
import { readJob } from './jobs'

const delivery = (over: Record<string, unknown> = {}, owner = 7) => ({
  action: 'queued',
  workflow_job: {
    id: 11,
    run_id: 22,
    name: 'build (macos)',
    workflow_name: 'Release',
    labels: ['self-hosted', 'macOS', 'ARM64'],
    status: 'queued',
    conclusion: null,
    runner_name: null,
    html_url: 'https://github.com/o/santree/actions/runs/22/job/11',
    created_at: '2026-12-08T10:00:00Z',
    started_at: null,
    completed_at: null,
    ...over,
  },
  repository: { name: 'santree', owner: { id: owner } },
})

const accounts = new Map([
  [7, 'me'],
  [9, 'an-org'],
])

describe('readJob', () => {
  it('names a trusted account’s repository by the name the box holds', () => {
    const r = readJob(delivery({}, 9), accounts)
    expect(r.kind === 'job' && r.job.repo).toBe('an-org/santree')
  })

  it('reads a queued job that asks for a self-hosted runner', () => {
    const r = readJob(delivery(), accounts)
    expect(r.kind).toBe('job')
    if (r.kind !== 'job') return
    expect(r.job).toMatchObject({
      id: 11,
      repo: 'me/santree',
      runId: 22,
      status: 'queued',
      labels: ['self-hosted', 'macOS', 'ARM64'],
      runnerName: null,
    })
    expect(r.job.queuedAt.toISOString()).toBe('2026-12-08T10:00:00.000Z')
  })

  it('carries the runner that took it', () => {
    const r = readJob(
      delivery({ status: 'in_progress', runner_name: 'dae-mbp-0a1b2c3d' }),
      accounts,
    )
    expect(r.kind === 'job' && r.job.runnerName).toBe('dae-mbp-0a1b2c3d')
  })

  it('ignores GitHub’s own runners, another owner, a held job and a bad payload', () => {
    expect(readJob(delivery({ labels: ['macos-15'] }), accounts)).toEqual({
      kind: 'ignore',
      reason: 'not-self-hosted',
    })
    expect(readJob(delivery({}, 8), accounts)).toEqual({ kind: 'ignore', reason: 'owner-mismatch' })
    expect(readJob(delivery({ status: 'waiting' }), accounts)).toEqual({
      kind: 'ignore',
      reason: 'waiting',
    })
    expect(readJob({ action: 'queued' }, accounts)).toEqual({
      kind: 'ignore',
      reason: 'bad-payload',
    })
  })

  it('keeps only a link to github.com', () => {
    const r = readJob(delivery({ html_url: 'https://example.com/x' }), accounts)
    expect(r.kind === 'job' && r.job.htmlUrl).toBe(null)
  })
})
