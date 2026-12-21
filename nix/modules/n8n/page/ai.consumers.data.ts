// AI › Consumers, n8n's slice. Its executions over the window and its
// workflows are the controller's (`ai.consumers.n8n`: the modules reader,
// through the module's declared calls in ../calls.nix, n8n's cursor at most
// four pages): it fills each field this leaves as an unanswered read leaves
// it, the key's scope notes included. 6.1.6 removed the page's reads.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'ai.consumers.n8n'

/** The window, in days: the AI category's. */
const DAYS = 14

type FlowRow = {
  id: string
  name: string | null
  active: boolean | null
  runs: number
  failed: number
  medianMs: number | null
  everyMs: number | null
  ago: string
  /** The draft differs from what a schedule runs: edited, not published. */
  unpublished: boolean
  /** Ran on a cadence and has missed it. */
  stalled: boolean
}

const localDay = (ms: number): string => new Date(ms).toLocaleDateString('en-CA')

export async function load(_call: ModuleCall, meta: PageMeta) {
  const version = await meta.imageTag('n8n')
  const now = Date.now()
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
      // Every day of the window, the empty ones too.
      daily: Array.from({ length: DAYS }, (_, i) => ({
        date: localDay(now - (DAYS - 1 - i) * 86400_000),
        runs: 0,
        failed: 0,
      })),
      window: { days: DAYS, runs: 0, failed: 0, running: 0, medianMs: null as number | null },
      flows: [] as FlowRow[],
      failures: [] as { name: string; ago: string }[],
      partial: false,
      archived: 0,
      note: null as string | null,
      nameNote: null as string | null,
    },
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
