// AI › Consumers, n8n's slice: its executions over the window and its
// workflows, read through its module's declared calls (../calls.nix). The
// executions are paged by n8n's cursor, at most four pages.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'ai.consumers.n8n'

/** The window, in days: the AI category's. */
const DAYS = 14
const DASH = '—'
const EXEC_PAGES = 4
const FAILED = new Set(['error', 'crashed'])
const RUNNING = new Set(['running', 'new', 'waiting'])

type Execution = {
  workflowId: string
  status: string
  startedAt: string
  stoppedAt?: string | null
}
type Page = { data?: Execution[]; nextCursor?: string | null } | null
type Flow = {
  id: string
  name: string
  active?: boolean
  isArchived?: boolean
  versionId?: string | null
  activeVersionId?: string | null
}

const localDay = (ms: number): string => new Date(ms).toLocaleDateString('en-CA')

function since(seconds: number): string {
  if (!Number.isFinite(seconds)) return DASH
  if (seconds < 45) return 'just now'
  if (seconds < 5400) return `${String(Math.round(seconds / 60))} min ago`
  if (seconds < 172800) return `${String(Math.round(seconds / 3600))}h ago`
  if (seconds < 63072000) return `${String(Math.round(seconds / 86400))}d ago`
  return `${String(Math.round(seconds / 31536000))}y ago`
}

function median(xs: number[]): number | null {
  if (xs.length === 0) return null
  const s = [...xs].sort((a, b) => a - b)
  return s[Math.floor(s.length / 2)] ?? null
}

/**
 * Newest first, as n8n answers. `refused` when the first page did not come;
 * `partial` when a later one did not, or there were more than four.
 */
async function listExecutions(
  call: ModuleCall,
): Promise<{ rows: Execution[]; refused: boolean; partial: boolean }> {
  const rows: Execution[] = []
  let cursor: string | null = null
  for (let page = 0; page < EXEC_PAGES; page++) {
    let body: Page
    try {
      body = (await (cursor === null
        ? call('executions')
        : call('executions-after', { cursor }))) as Page
    } catch {
      // A cursor the reader will not put in a path is a page not read.
      body = null
    }
    if (body === null) return { rows, refused: page === 0, partial: page > 0 }
    rows.push(...(body.data ?? []))
    cursor = body.nextCursor ?? null
    if (cursor === null) return { rows, refused: false, partial: false }
  }
  return { rows, refused: false, partial: true }
}

export async function load(call: ModuleCall, meta: PageMeta) {
  const version = await meta.imageTag('n8n')
  const [execs, flows] = await Promise.all([
    meta.owned ? { rows: [] as Execution[], refused: true, partial: false } : listExecutions(call),
    call('workflows') as Promise<{ data?: Flow[] } | null>,
  ])

  // Archived workflows are kept by n8n but are not part of what runs.
  const all = flows?.data ?? []
  const live = all.filter((f) => f.isArchived !== true)
  const known = new Map(live.map((f) => [f.id, f]))
  const now = Date.now()
  const floor = now - DAYS * 86400_000

  const rows = execs.rows
    .map((e) => ({ ...e, at: Date.parse(e.startedAt) }))
    .filter((e) => Number.isFinite(e.at) && e.at >= floor)
    .sort((a, b) => b.at - a.at)

  // Every day of the window, the empty ones too.
  const dates = Array.from({ length: DAYS }, (_, i) => localDay(now - (DAYS - 1 - i) * 86400_000))
  const byDate = new Map(dates.map((d) => [d, { date: d, runs: 0, failed: 0 }]))
  for (const e of rows) {
    const day = byDate.get(localDay(e.at))
    if (day === undefined) continue
    day.runs++
    if (FAILED.has(e.status)) day.failed++
  }

  // An active workflow with no run in the window still gets a row.
  const perFlow = new Map<string, typeof rows>()
  for (const f of live) if (f.active === true) perFlow.set(f.id, [])
  const archivedIds = new Set(all.filter((f) => f.isArchived === true).map((f) => f.id))
  for (const e of rows) {
    if (archivedIds.has(e.workflowId)) continue
    perFlow.set(e.workflowId, [...(perFlow.get(e.workflowId) ?? []), e])
  }

  const flowRows = [...perFlow].map(([id, mine]) => {
    const flow = known.get(id)
    const last = mine[0]?.at ?? now
    const durations = mine
      .filter((e) => typeof e.stoppedAt === 'string' && e.stoppedAt !== '')
      .map((e) => Date.parse(e.stoppedAt ?? '') - e.at)
      .filter((d) => Number.isFinite(d) && d >= 0)
    const gaps = mine.slice(1).map((e, i) => (mine[i]?.at ?? 0) - e.at)
    const every = mine.length >= 4 ? median(gaps) : null
    return {
      id,
      name: flow?.name ?? null,
      active: flow === undefined ? null : flow.active === true,
      runs: mine.length,
      failed: mine.filter((e) => FAILED.has(e.status)).length,
      medianMs: median(durations),
      everyMs: every,
      ago: mine.length === 0 ? DASH : since((now - last) / 1000),
      // The draft differs from what a schedule runs: edited, not published.
      unpublished:
        flow?.activeVersionId != null &&
        flow.versionId != null &&
        flow.versionId !== flow.activeVersionId,
      // Ran on a cadence and has missed it: the only trace a workflow that
      // stops firing leaves.
      stalled: every !== null && every > 0 && now - last > every * 2.5 && flow?.active !== false,
    }
  })

  return {
    n8n: {
      url: meta.base('n8n'),
      version,
      // While the controller holds `ai.consumers.feeds` its feed reader fills
      // the gap (binding `n8n`) from the pending one left here.
      gap: meta.owns('ai.consumers.feeds')
        ? { ...meta.emptyGap, installed: version, note: 'the release feed did not answer' }
        : await meta.gap('n8n-io/n8n', version, {
            tag: '^n8n@(\\d+\\.\\d+\\.\\d+)$',
            sameMajor: true,
          }),
      daily: dates.map((d) => byDate.get(d) ?? { date: d, runs: 0, failed: 0 }),
      window: {
        days: DAYS,
        runs: rows.length,
        failed: rows.filter((e) => FAILED.has(e.status)).length,
        running: rows.filter((e) => RUNNING.has(e.status)).length,
        medianMs: median(
          rows
            .filter((e) => typeof e.stoppedAt === 'string' && e.stoppedAt !== '')
            .map((e) => Date.parse(e.stoppedAt ?? '') - e.at)
            .filter((d) => Number.isFinite(d) && d >= 0),
        ),
      },
      flows: flowRows.sort(
        (a, b) => b.runs - a.runs || (a.name ?? a.id).localeCompare(b.name ?? b.id),
      ),
      failures: rows
        .filter((e) => FAILED.has(e.status))
        .slice(0, 6)
        .map((e) => ({
          name: known.get(e.workflowId)?.name ?? e.workflowId.slice(0, 8),
          ago: since((now - e.at) / 1000),
        })),
      partial: execs.partial,
      archived: all.length - live.length,
      note: execs.refused
        ? 'n8n refused the executions API. The key needs the execution:read scope. Make one ' +
          'in Settings → n8n API and put it in stacks/daedalus/service-keys.sops as N8N_API_KEY.'
        : null,
      nameNote:
        !execs.refused && flows === null
          ? 'The API key cannot read workflows, so these are ids and their on/off state is unknown. ' +
            'Re-issue it in Settings → n8n API with the workflow:read scope.'
          : null,
    },
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
