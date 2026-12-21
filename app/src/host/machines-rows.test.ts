import { getTableColumns } from 'drizzle-orm'
import { describe, expect, it } from 'vitest'
import { fromImage } from './machines-rows'
import { nodes, runnerJobs, runners } from './machines-shapes'

// The images the controller answers are `to_jsonb(row)` of Postgres's rows
// (agent/src/controller/api/mod.rs `machines.rows`): column names,
// timestamps as text, jsonb as JSON. Each must read as the row Drizzle reads.

describe('fromImage', () => {
  it('reads a node image as the row the table gives', () => {
    const row = fromImage(nodes, {
      id: '0123456789abcdef',
      public_key: 'AAAA',
      state: 'approved',
      hostname: 'pc',
      os: 'linux',
      arch: 'x86_64',
      agent_version: '0.40.0',
      mac: null,
      lan_ip: '192.168.0.9',
      first_seen_at: '2026-12-01T10:00:00.123456+00:00',
      last_seen_at: '2026-12-19T21:30:00+00:00',
      approved_at: '2026-12-01T10:00:01+00:00',
      approved_by: 'admin',
      revoked_at: null,
      policy: { displayName: 'PC', providers: { lemonade: { offer: true } } },
      policy_changed_by: 'admin',
      policy_changed_at: '2026-12-18T10:00:00+00:00',
      device: null,
    })
    expect(row.id).toBe('0123456789abcdef')
    expect(row.publicKey).toBe('AAAA')
    expect(row.agentVersion).toBe('0.40.0')
    expect(row.lanIp).toBe('192.168.0.9')
    expect(row.firstSeenAt).toBeInstanceOf(Date)
    expect(row.firstSeenAt.toISOString()).toBe('2026-12-01T10:00:00.123Z')
    expect(row.lastSeenAt.toISOString()).toBe('2026-12-19T21:30:00.000Z')
    expect(row.revokedAt).toBeNull()
    expect(row.policy).toEqual({ displayName: 'PC', providers: { lemonade: { offer: true } } })
    expect(row.device).toBeNull()
    // Every column the table has, and no other key.
    expect(Object.keys(row).sort()).toEqual(Object.keys(getTableColumns(nodes)).sort())
  })

  it('reads a column the image lacks as null', () => {
    const row = fromImage(nodes, { id: 'x', hostname: 'pc' })
    expect(row.device).toBeNull()
    expect(row.approvedAt).toBeNull()
  })

  it('reads the runner tables: numbers, booleans, arrays and times', () => {
    const job = fromImage(runnerJobs, {
      id: 41234567890,
      repo: 'iris',
      run_id: 9876543210,
      name: 'build',
      workflow: 'ci',
      labels: ['self-hosted', 'linux'],
      status: 'queued',
      conclusion: null,
      runner_name: null,
      trusted: true,
      trust_note: null,
      html_url: null,
      queued_at: '2026-12-19T10:00:00+00:00',
      started_at: null,
      completed_at: null,
      updated_at: '2026-12-19T10:00:01+00:00',
    })
    expect(job.id).toBe(41234567890)
    expect(job.runId).toBe(9876543210)
    expect(job.labels).toEqual(['self-hosted', 'linux'])
    expect(job.trusted).toBe(true)
    expect(job.queuedAt.toISOString()).toBe('2026-12-19T10:00:00.000Z')
    expect(job.startedAt).toBeNull()
    const runner = fromImage(runners, {
      name: 'box-1',
      node_id: '0123456789abcdef',
      repo: 'iris',
      labels: ['linux'],
      github_id: 77,
      state: 'up',
      job_id: null,
      outcome: null,
      version: '2.330.0',
      created_at: '2026-12-19T10:00:00+00:00',
      ended_at: null,
    })
    expect(runner.nodeId).toBe('0123456789abcdef')
    expect(runner.githubId).toBe(77)
    expect(runner.jobId).toBeNull()
    expect(runner.createdAt).toBeInstanceOf(Date)
  })
})
