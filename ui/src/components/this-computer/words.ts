import type {
  ClaudeState,
  LinkStatus,
  RunPhase,
  TunnelStatus,
} from '../../host/controller/generated'
import type { Playing, ThisComputer } from '../../lib/client/computer'
import type { ThisPhone } from '../../lib/client/phone'
import type { Tone } from '../../lib/tone'
import type { Box } from './use-computer'

// What this computer's page says, as pure functions of what its service said.

export type Said = { tone: Tone; title: string; sub: string }

/** The one sentence about this computer and the box. */
export function linkWords(c: ThisComputer): Said {
  if (c.switchedOff)
    return {
      tone: 'bad',
      title: 'The agent service is switched off',
      sub: 'Turn it on in Login Items, and this page fills in.',
    }
  if (c.dashboard === null)
    return {
      tone: 'bad',
      title: 'The agent service is not answering',
      sub: c.error ?? 'It may be starting, updating or stopped.',
    }
  if (c.controller) return { tone: 'ok', title: 'This computer is the box', sub: '' }
  const l = c.dashboard.status.controller
  if (l === null || l.state === 'unpaired')
    return { tone: 'muted', title: 'Not joined', sub: 'This computer belongs to no box yet.' }
  return joined(l)
}

function joined(l: LinkStatus): Said {
  const box = l.address === null ? '' : `Box at ${l.address}`
  const sub = l.error ?? box
  switch (l.state) {
    case 'connecting':
      return { tone: 'warn', title: 'Connecting to the box', sub }
    case 'pending':
      return {
        tone: 'warn',
        title:
          l.pairing_code === null
            ? 'Waiting for approval'
            : `Waiting for approval: ${l.pairing_code}`,
        sub: 'In Daedalus, Devices › Add and manage, check that the digits are the same and approve.',
      }
    case 'revoked':
      return {
        tone: 'bad',
        title: 'Removed from the box',
        sub: 'The box no longer accepts this computer.',
      }
    case 'key-changed':
      return {
        tone: 'bad',
        title: "The box's key changed",
        sub: 'This computer will not talk to it until it joins again.',
      }
    case 'refused':
      return { tone: 'bad', title: 'Refused by the box', sub }
    default:
      return l.connected
        ? { tone: 'ok', title: 'Connected', sub: box }
        : { tone: 'bad', title: 'Disconnected', sub }
  }
}

/** Whether this computer has a box to belong to, as far as it can tell. */
export const isJoined = (c: ThisComputer): boolean => {
  const l = c.dashboard?.status.controller
  return c.controller || (l != null && l.state !== null && l.state !== 'unpaired')
}

/** WireGuard gives a session up after this long without a handshake. */
const STALE_SECS = 180

export function tunnelWords(t: TunnelStatus): [Tone, string] {
  if (t.error !== null) return ['bad', 'Down']
  if (t.last_handshake_secs === null) return ['warn', 'No handshake yet']
  return t.last_handshake_secs < STALE_SECS ? ['ok', 'Up'] : ['warn', 'Stale']
}

export const CLAUDE: Record<ClaudeState, [Tone, string]> = {
  off: ['muted', 'Off'],
  'not-installed': ['muted', 'Not installed'],
  starting: ['warn', 'Starting'],
  running: ['ok', 'Running'],
  waiting: ['warn', 'Waiting'],
  stopped: ['bad', 'Stopped'],
  'no-session': ['warn', 'Nobody is logged in'],
  unknown: ['muted', 'Unknown'],
}

export const RUN: Record<RunPhase, [Tone, string]> = {
  preparing: ['warn', 'Preparing'],
  running: ['info', 'Running'],
  finished: ['ok', 'Finished'],
  failed: ['bad', 'Failed'],
  stopped: ['muted', 'Stopped'],
  unknown: ['muted', 'Unknown'],
}

const PHASES: Record<string, string> = {
  None: 'Not in a game',
  Lobby: 'In the lobby',
  Matchmaking: 'Looking for a match',
  CheckedIntoTournament: 'Checked into a tournament',
  ReadyCheck: 'Match found',
  ChampSelect: 'Choosing champions',
  GameStart: 'Loading the game',
  InProgress: 'In a game',
  Reconnect: 'Reconnecting',
  WaitingForStats: 'Waiting for stats',
  PreEndOfGame: 'Game over',
  EndOfGame: 'Game over',
  playing: 'In a game',
  reading: 'Reading a recording',
  ended: 'Game over',
}

export function gameWords(g: Playing): [Tone, string] {
  if (g.error !== null) return ['bad', g.error]
  if (!g.running) return ['muted', 'Not running']
  const inGame = g.phase === 'InProgress' || g.phase === 'playing'
  return [inGame ? 'info' : 'ok', PHASES[g.phase ?? ''] ?? g.phase ?? 'Running']
}

/** `rolling_back` as "Rolling back". */
export const plain = (s: string): string => {
  const t = s.replace(/[_-]/g, ' ')
  return t.charAt(0).toUpperCase() + t.slice(1)
}

/** The one sentence about this phone and the box. */
export function phoneWords(p: ThisPhone, box: Box): Said {
  if (box === 'removed' || p.link === 'revoked')
    return {
      tone: 'bad',
      title: 'Removed from the box',
      sub: 'The box no longer accepts this device.',
    }
  if (box === 'here') return { tone: 'ok', title: 'Connected', sub: `Box at ${p.box}` }
  if (box === 'asking')
    return { tone: 'warn', title: 'Connecting to the box', sub: `Box at ${p.box}` }
  return { tone: 'bad', title: 'Disconnected', sub: p.error ?? `Box at ${p.box}` }
}
