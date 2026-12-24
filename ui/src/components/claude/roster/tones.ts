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
  dormant: 'left behind',
  orphan: 'no transcript',
  resumable: 'can go on',
}

/** The board's group band for each population: its name, and what it means. */
export const STATE_GROUP: Record<SessionState, { title: string; note: string }> = {
  alive: { title: 'Connected', note: 'Running now' },
  background: { title: 'Background', note: 'Agents that work by themselves' },
  orphan: { title: 'No transcript', note: 'Running, and its text was not found' },
  dormant: { title: 'Left behind', note: 'An agent that ended without being removed' },
  resumable: { title: 'Can go on', note: 'Not running. Resume continues the same conversation.' },
}

/** The word a row says while its verb is at work. */
export const DOING = {
  resume: 'Resuming',
  'stop-unit': 'Stopping',
  'stop-agent': 'Stopping',
  'remove-agent': 'Removing',
}
