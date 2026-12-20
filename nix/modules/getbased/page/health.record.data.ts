// Health › Record: getbased, its relay and the agent tools. getbased keeps
// every profile in the browser that opened it, so the server side is
// versions and one health answer: the knowledge base's, read through the
// module's declared call (../calls.nix). The app and the agents are pinned
// by commit, so their update state is commits-since, not a release gap.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'health.record.rag'

/**
 * The tab's release and commit gaps (6.2.4): while the controller holds this
 * input its feed reader fills each from the pending one left here, which
 * carries only what runs.
 */
const FEEDS = 'health.record.feeds'
const PENDING = 'the release feed did not answer'

export async function load(call: ModuleCall, meta: PageMeta) {
  const relayVersion = await meta.imageTag('getbased-relay')
  const ragUrl = meta.base('getbased-rag')
  const fed = meta.owns(FEEDS)
  // No commit to count from is no gap, on both sides (`EMPTY_COMMITS`).
  const commits = (source: string, rev: string | null) =>
    !fed
      ? meta.commits(source, rev)
      : rev === null
        ? { running: null, builtOn: null, behind: [], note: null }
        : { running: rev, builtOn: null, behind: [], note: PENDING }
  const [build, relayGap, agentsBuild, ragHealth] = await Promise.all([
    commits('getbased', meta.env('GETBASED_REV') || null),
    fed
      ? { ...meta.emptyGap, installed: relayVersion, note: PENDING }
      : meta.gap('getbased-relay', relayVersion),
    commits('getbased-agents', meta.env('GETBASED_AGENTS_REV') || null),
    call('health') as Promise<{ rag_ready?: boolean; chunks?: number } | null>,
  ])
  return {
    url: meta.base('getbased'),
    // What a device's sync setting must name: the relay as `wss://`.
    relayUrl: meta.base('getbased-relay').replace(/^https:/, 'wss:'),
    build,
    relay: { version: relayVersion, gap: relayGap },
    agents: {
      build: agentsBuild,
      rag: {
        version: meta.env('GETBASED_RAG_VERSION') || null,
        url: ragUrl,
        health:
          ragHealth === null
            ? null
            : { ready: ragHealth.rag_ready === true, chunks: ragHealth.chunks ?? 0 },
      },
      library: {
        version: meta.env('GETBASED_DASHBOARD_VERSION') || null,
        url: meta.base('getbased-library'),
      },
      mcp: { version: meta.env('GETBASED_MCP_VERSION') || null },
    },
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
