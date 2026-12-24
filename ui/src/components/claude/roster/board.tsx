/* ── the roster ───────────────────────────────────────────────────────────

   Everything a machine could still be asked about, joined from two sources
   that disagree on purpose (lib/claude-roster.ts), and the page's only list
   of connected sessions: one population in two lists would mean holding both
   to answer "what is running". A connected session's own facts — the
   claude.ai id, the CLI's name, RSS, CPU, its activity clock — are on its
   row. The `StatStrip` above is not a duplicate: `N of <max>` is a fact
   about the server, not about a session.

   The same board on the box (Apps › AI › Claude) and on every machine's Claude
   tab: `node` null is the box's controller, an id is that machine. */

import { useRouter } from '@tanstack/react-router'
import { useState } from 'react'
// Pure: lib/agent/roster decodes the agent's roster; nothing here needs the machine.
import type { Roster, SessionAction } from '../../../host/controller/generated'
import type { ClaudeSession } from '../../../lib/agent/roster'
import { countByState, type RosterEntry, sessionRows } from '../../../lib/claude-roster'
import { num } from '../../../lib/format'
import { claudeSessionFn, fetchClaudeActionFn } from '../../../server/claude'
import { ARM_MS } from '../../armed-confirm'
import { useEsc } from '../../esc'
import { TABLE, TableGroup } from '../../table'
import { TableSection } from '../../table-section'
import { CAPTION, EMPTY } from '../../tokens'
import { Button } from '../../ui/button'
import { useArmedKey } from '../../use-armed'
import { useVerbRequest } from '../../verb-request'
import { CycleSessionsControl } from '../controls/cycle-sessions'
import { RosterRow } from './row'
import { STATE_GROUP } from './tones'

/** As many rows as read as a list rather than as a log. The rest are counted. */
const ROSTER_ROWS = 24
/** Drawn before one asks for all. */
const FIRST = 6

/** How long one verb may stay `running` in the roster before the board stops waiting. */
const VERB_WAIT_MS = 60_000

const VERB: Record<'resume' | 'stop-unit' | 'stop-agent' | 'remove-agent', SessionAction> = {
  resume: 'resume',
  'stop-unit': 'stop',
  'stop-agent': 'stop',
  'remove-agent': 'remove',
}

export function RosterBoard({
  roster,
  sessions,
  node,
  holds,
  missing,
  errors,
}: {
  roster: Roster | null
  sessions: ClaudeSession[]
  /** The machine; null is the box's own controller. */
  node: string | null
  /** The CLI version the box's flake holds, for the cycle; null on a machine. */
  holds: string | null
  /** Why there is no roster, or null. */
  missing: string | null
  errors: string[]
}) {
  const router = useRouter()
  const rows = sessionRows(roster, sessions)
  // Session files with no process behind them. Not rows — there is nothing
  // running to draw — and not an error either, so a count is the whole of
  // what to say.
  const stale = sessions.filter((s) => !s.alive).length
  const [all, setAll] = useState(false)
  useEsc(all, () => setAll(false))
  const shown = rows.slice(0, all ? ROSTER_ROWS : FIRST)
  const counts = countByState(rows)

  // ONE poller and ONE armed row for the whole board: the poller follows one
  // request id at a time, so two rows acting at once would lose one's outcome,
  // and arming a second row must disarm the first.
  const [armed, arm, disarm] = useArmedKey<string>(ARM_MS)
  const [acted, setActed] = useState<string | null>(null)
  const {
    busy: running,
    outcome,
    start,
  } = useVerbRequest({
    get: (request) => fetchClaudeActionFn({ data: { node, request } }),
    waitMs: VERB_WAIT_MS,
    onSettle: () => {
      void router.invalidate()
    },
  })

  return (
    // A list, so its heading stands outside the frame like every other table
    // on the page, and the rows run edge to edge inside it.
    <TableSection
      className="mt-6"
      title="Sessions"
      aside={missing !== null && rows.length === 0 ? 'Not read yet' : populationLine(rows)}
    >
      {/* Without a roster the connected sessions (from the report) are still
          drawn; what is missing is the rest — transcripts, agents, verbs. */}
      {missing !== null && (
        <p className={EMPTY}>
          Not everything was read: {missing}. What can go on, and stopping or resuming, come back
          with the next report.
        </p>
      )}
      {rows.length === 0 ? (
        missing === null && (
          <p className={EMPTY}>
            No sessions. Start one from claude.ai or the app, and it is here within a minute.
          </p>
        )
      ) : (
        <ul className={TABLE}>
          {shown.map((r, i) => [
            // A band where the population changes: the rows arrive sorted by
            // state, so each group is named once instead of a chip per row.
            (i === 0 || shown[i - 1]?.state !== r.state) && (
              <TableGroup
                key={`g-${r.state}`}
                title={`${STATE_GROUP[r.state].title}, ${num(counts[r.state])}`}
                note={STATE_GROUP[r.state].note}
                // On a phone the explanation stacks under the title instead of
                // wrapping the title itself into three lines.
                className="max-[40rem]:h-auto max-[40rem]:flex-col max-[40rem]:items-start max-[40rem]:gap-0.5 max-[40rem]:py-2 [&>span:first-child]:whitespace-nowrap"
              />
            ),
            <RosterRow
              key={r.key}
              row={r}
              acting={acted === r.key}
              armed={armed === r.key}
              busy={running}
              outcome={outcome}
              onArm={() => {
                arm(r.key)
              }}
              onCancel={disarm}
              onConfirm={(control) => {
                disarm()
                setActed(r.key)
                start(async () => {
                  const sent = await claudeSessionFn({
                    data: { node, action: VERB[control.kind], session: control.session },
                  })
                  return { ok: true, value: sent.request }
                })
              }}
            />,
          ])}
        </ul>
      )}

      {rows.length > FIRST && (
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="mt-4 w-fit self-start"
          aria-expanded={all}
          onClick={() => {
            setAll(!all)
          }}
        >
          {all ? 'Fewer' : `Show ${num(Math.min(rows.length, ROSTER_ROWS))}`}
        </Button>
      )}

      {all && rows.length > shown.length && (
        <p className={CAPTION}>
          And {num(rows.length - shown.length)} older, of {num(roster?.transcript_total ?? 0)} kept
          there.
          {(roster?.empty_count ?? 0) > 0 && (
            <>
              {' '}
              {num(roster?.empty_count ?? 0)} {roster?.empty_count === 1 ? 'was' : 'were'} opened
              and never used.
            </>
          )}
        </p>
      )}

      {/* Handed the board's own `running`: the poller follows one request at
          a time, so a cycle and a row button must never be pressed at once. */}
      {node === null && <CycleSessionsControl rows={rows} holds={holds} boardBusy={running} />}

      {stale > 0 && (
        <p className={CAPTION}>
          {num(stale)} {stale === 1 ? 'session' : 'sessions'} ended without a goodbye. Watch it only
          if it grows.
        </p>
      )}

      {errors.length > 0 && (
        <p className={CAPTION}>Not everything could be read: {errors.join('; ')}.</p>
      )}
    </TableSection>
  )
}

/* `dormant` counted apart from `background` and `resumable`, because it is
   the population most easily read as one of them: a background RECORD with no
   process behind it is not running, and it is not resumable either — the CLI
   still owns that conversation.

   Only the populations that exist. Five counts with zeroes in three of them is
   a legend, not a reading — and the board's whole argument is that these five
   are different things, which is easiest to see when only the present ones
   are named. */
function populationLine(rows: RosterEntry[]): string {
  if (rows.length === 0) return 'None'
  const counts = countByState(rows)
  return (
    [
      [counts.alive, 'at work'],
      [counts.background, 'background'],
      [counts.dormant, 'left behind'],
      [counts.orphan, 'no transcript'],
      [counts.resumable, 'can go on'],
    ] as const
  )
    .filter(([k]) => k > 0)
    .map(([k, word]) => `${num(k)} ${word}`)
    .join(', ')
}
