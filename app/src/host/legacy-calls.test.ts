import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, describe, expect, it } from 'vitest'
import {
  beat,
  classify,
  countCall,
  countInto,
  countQuery,
  countRequest,
  type Ledger,
  openLedger,
  queryKind,
  startLegacyCalls,
  stopLegacyCalls,
} from './legacy-calls'

describe('the ledger', () => {
  it('opens a first window with no gap', () => {
    const l = openLedger(null, 'node', 'b1', 1000)
    expect(l.since).toBe(1000)
    expect(l.windows).toHaveLength(1)
    expect(l.gaps).toEqual([])
  })

  it('carries counts over a clean restart without a gap', () => {
    const l = openLedger(null, 'node', 'b1', 1000)
    countInto(l, 'recv', 'socket:auth', 1001)
    beat(l, 1100)
    const w = l.windows.at(-1)
    if (w) w.clean = true
    const back = openLedger(JSON.parse(JSON.stringify(l)) as Ledger, 'node', 'b2', 5000)
    expect(back.totals['recv socket:auth']).toBe(1)
    expect(back.since).toBe(1000)
    expect(back.gaps).toEqual([])
  })

  it('records a gap after the last beat of an unclean stop', () => {
    const l = openLedger(null, 'node', 'b1', 1000)
    beat(l, 1060)
    const back = openLedger(l, 'node', 'b1', 9000)
    expect(back.gaps).toEqual([
      {
        from: 1060,
        to: 1090,
        why: 'stopped without a clean stop: counts after the last write may be lost',
      },
    ])
  })

  it('records an unreadable ledger as a gap from the beginning', () => {
    const l = openLedger(new Error('Unexpected end of JSON input'), 'node', 'b1', 1000)
    expect(l.gaps[0]?.from).toBe(0)
    expect(l.gaps[0]?.why).toContain('unreadable')
  })

  it('keeps labels bounded', () => {
    const l = openLedger(null, 'node', 'b1', 0)
    countInto(l, 'recv', 'Evil"}', 1)
    expect(l.totals['recv other']).toBe(1)
  })
})

describe('the names', () => {
  it('names the audit’s fifteen routes as the agent does', () => {
    expect(classify('/api/healthz')).toBe('healthz')
    expect(classify('/api/auth/callback/pocket-id')).toBe('auth')
    expect(classify('/api/github/webhook')).toBe('github-webhook')
    expect(classify('/api/agent/enroll')).toBe('agent-enroll')
    expect(classify('/api/node/pair')).toBe('node-pair')
    expect(classify('/api/v1/status')).toBe('v1')
    expect(classify('/api/app-icon/iris')).toBe('app-icon')
    expect(classify('/api/profile-picture')).toBe('profile-picture')
    expect(classify('/api/shot-run/r/a.png')).toBe('shot-run')
    expect(classify('/api/deploy-shot/iris')).toBe('deploy-shot')
    expect(classify('/settings/github/callback')).toBe('github-callback')
    expect(classify('/mcp')).toBe('mcp')
    expect(classify('/mcp/league')).toBe('mcp-league')
    expect(classify('/mcp/aoe')).toBe('mcp-aoe')
    expect(classify('/api/controller/bootstrap')).toBe('controller:bootstrap')
    expect(classify('/_serverFn/abc')).toBe('server-fn')
    expect(classify('/apps')).toBe('page')
  })

  it('reads a query by its first word', () => {
    expect(queryKind('SELECT 1')).toBe('read')
    expect(queryKind(' with x as (select 1) select * from x')).toBe('read')
    expect(queryKind('insert into "settings" ...')).toBe('write')
    expect(queryKind('begin')).toBe('tx')
    expect(queryKind('vacuum')).toBe('other')
  })
})

describe('the process’s ledger', () => {
  const dirs: string[] = []
  afterEach(() => {
    stopLegacyCalls()
    delete process.env.LEGACY_CALLS_FILE
    for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true })
  })

  it('counts nothing until started, then writes a clean stop', () => {
    const dir = mkdtempSync(join(tmpdir(), 'legacy-calls-'))
    dirs.push(dir)
    const file = join(dir, 'node.json')
    countCall('job', 'controller-link')
    process.env.LEGACY_CALLS_FILE = file
    startLegacyCalls()
    countRequest('socket', new Request('http://x/api/controller/bootstrap'))
    countRequest('tcp', new Request('http://x/assets/a.js'), 'static')
    countQuery('select 1')
    countCall('job', 'controller-link')
    stopLegacyCalls()
    const l = JSON.parse(readFileSync(file, 'utf8')) as Ledger
    expect(l.totals).toEqual({
      'recv socket:controller:bootstrap': 1,
      'recv tcp:static': 1,
      'db read': 1,
      'job controller-link': 1,
    })
    expect(l.windows.at(-1)?.clean).toBe(true)
  })

  it('carries an unreadable file on as a gap', () => {
    const dir = mkdtempSync(join(tmpdir(), 'legacy-calls-'))
    dirs.push(dir)
    const file = join(dir, 'node.json')
    writeFileSync(file, '{')
    process.env.LEGACY_CALLS_FILE = file
    startLegacyCalls()
    stopLegacyCalls()
    const l = JSON.parse(readFileSync(file, 'utf8')) as Ledger
    expect(l.gaps[0]?.why).toContain('unreadable')
  })
})
