import type { Session, SessionStat } from '../../host/controller/generated'

// A machine's roster of Claude Code sessions, as its agent writes it
// (agent/src/claude/roster/): `claude.roster` on the box's controller,
// `nodes.claude_roster` for every other machine. The same document either
// way, so one decoder, held to the generated type; lib/claude-roster.ts joins
// it into the rows the Claude pages draw.
//
// Pure: no socket. host/controller/ reads the answers.

/** A connected session, with its cost where the roster measured it. */
export type ClaudeSession = Session & {
  cpu_ms: number | null
  rss_bytes: number | null
  log_bytes: number | null
}

/**
 * The report's sessions with the roster's per-process cost joined on by pid.
 *
 * `last_activity_at` becomes the later of two clocks: the session file's own
 * (the report) and the bridge debug log's mtime (the roster). Both, because a
 * session with no `cse_…` has no debug log, and the bridge log moves on
 * traffic the session file does not record. An idle reading of hours is a
 * session waiting, not a session broken.
 */
export function withStats(
  sessions: readonly Session[],
  stats: readonly SessionStat[],
): ClaudeSession[] {
  const byPid = new Map(stats.map((s) => [s.pid, s]))
  return sessions.map((s) => {
    const st = s.alive ? byPid.get(s.pid) : undefined
    const clocks = [s.last_activity_at, st?.bridge_at ?? null].filter((c) => c !== null)
    return {
      ...s,
      last_activity_at: clocks.length === 0 ? null : Math.max(...clocks),
      cpu_ms: st?.cpu_ms ?? null,
      rss_bytes: st?.rss_bytes ?? null,
      log_bytes: st?.log_bytes ?? null,
    }
  })
}
