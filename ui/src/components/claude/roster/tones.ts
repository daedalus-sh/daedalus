// How each roster population reads: its chip's tone and word, and the name of
// its group on the board (rows are grouped by state, so the group says it once).
import type { SessionState } from '../../../lib/claude-roster'
import type { Tone } from '../../../lib/tone'

export const STATE_TONE: Record<SessionState, Tone> = {
  alive: 'ok',
  background: 'info',
  // Not `info`, and not `warn` either: a dormant record is neither running nor
  // broken. It is a leftover, and it should read as quietly as the resumable
  // tail rather than borrowing the colour of the two live populations.
  dormant: 'muted',
  orphan: 'warn',
  resumable: 'muted',
}

export const STATE_LABEL: Record<SessionState, string> = {
  alive: 'alive',
  background: 'background',
  dormant: 'dormant',
  orphan: 'No record',
  resumable: 'resumable',
}

/** The board's group band for each population: its name, and what it means. */
export const STATE_GROUP: Record<SessionState, { title: string; note: string }> = {
  alive: { title: 'Connected', note: 'Running now' },
  background: { title: 'Background', note: 'Agents that run on their own' },
  orphan: { title: 'Without a record', note: 'It runs, and its text was not found' },
  dormant: { title: 'Left over', note: 'Agents that stopped and were not removed' },
  resumable: { title: 'To pick up again', note: 'Nothing runs them' },
}
