import type {
  ClaudeState,
  Game,
  LinkStatus,
  RunPhase,
  TunnelStatus,
} from '../../host/controller/generated'
import type { ThisComputer } from '../../lib/client/computer'
import { TROUBLE } from '../../lib/client/error'
import type { Link } from '../../lib/client/link'
import type { ThisPhone } from '../../lib/client/phone'
import { DASH, duration } from '../../lib/format'
import type { Tone } from '../../lib/tone'

// What this computer's page says, as pure functions of what its service said.

export type Said = { tone: Tone; title: string; sub: string }

/** The one sentence about this computer and the server. */
export function linkWords(c: ThisComputer): Said {
  if (c.switchedOff)
    return {
      tone: 'bad',
      title: 'Daedalus is switched off',
      sub: 'Turn it on in Login Items, and this page fills in.',
    }
  if (c.dashboard === null)
    return {
      tone: 'bad',
      title: 'Daedalus does not answer',
      sub: c.error ?? 'It may be starting, updating or stopped.',
    }
  if (c.controller) return { tone: 'ok', title: 'This computer is your home', sub: '' }
  const { home } = c.dashboard
  if (home?.on === true)
    return home.problem === null
      ? { tone: 'ok', title: 'Your home is here', sub: '' }
      : { tone: 'bad', title: 'Your home does not run', sub: home.problem }
  const l = c.dashboard.status.controller
  if (l === null || l.state === 'unpaired')
    return { tone: 'muted', title: 'Not joined', sub: 'This computer belongs to no home yet.' }
  return joined(l)
}

function joined(l: LinkStatus): Said {
  const at = l.address === null ? '' : `Home at ${l.address}`
  const sub = l.error === null ? at : l.error.charAt(0).toUpperCase() + l.error.slice(1)
  switch (l.state) {
    case 'connecting':
      return { tone: 'warn', title: 'Connecting to your home', sub }
    case 'pending':
      return {
        tone: 'warn',
        title:
          l.pairing_code === null
            ? 'Waiting for approval'
            : `Waiting for approval: ${l.pairing_code}`,
        sub: 'In Daedalus, Computers › Add and manage, check that the digits are the same and approve.',
      }
    case 'revoked':
      return {
        tone: 'bad',
        title: 'Removed from your home',
        sub: 'It no longer accepts this computer.',
      }
    case 'key-changed':
      return {
        tone: 'bad',
        title: 'Your home’s key changed',
        sub: 'This computer will not talk to it until it joins again.',
      }
    case 'refused':
      return { tone: 'bad', title: 'Refused by your home', sub }
    default:
      return l.connected
        ? { tone: 'ok', title: 'Connected', sub: at }
        : { tone: 'bad', title: 'Not connected', sub }
  }
}

/** Whether this computer belongs to a home, another's or its own, as far as it can tell. */
export const isJoined = (c: ThisComputer): boolean => {
  const l = c.dashboard?.status.controller
  return c.controller || keepsHome(c) || (l != null && l.state !== null && l.state !== 'unpaired')
}

/** It keeps a home of its own, and somebody owns that. */
export const keepsHome = (c: ThisComputer): boolean =>
  c.dashboard?.home?.on === true && c.dashboard.home.owned

/** Its app can ask for the server's pages in the browser: nothing to copy. */
export const canSignIn = (c: ThisComputer): boolean =>
  isJoined(c) &&
  !keepsHome(c) &&
  !c.controller &&
  c.device === null &&
  c.platform === 'macos' &&
  c.boxUrl !== null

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

export function gameWords(g: Game): [Tone, string] {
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

/** The one sentence about this phone and the server. */
export function phoneWords(p: ThisPhone, { at, trouble }: Link): Said {
  if (at === 'here' || at === 'updated')
    return { tone: 'ok', title: 'Connected', sub: `Home at ${p.box}` }
  if (at !== 'away') return { tone: 'warn', title: 'Connecting', sub: `Home at ${p.box}` }
  if (trouble === 'removed')
    return {
      tone: 'bad',
      title: 'Removed',
      sub: 'Your home no longer accepts this phone or computer. Pair it again with a new code.',
    }
  return { tone: 'warn', title: 'Not connected', sub: TROUBLE[trouble ?? 'server'] }
}

const NODE_LINK: Record<string, string> = {
  approved: 'Up',
  connecting: 'Connecting',
  pending: 'Waiting for approval',
  revoked: 'Removed',
  refused: 'Refused',
  'key-changed': 'Your home’s key changed',
}

/** How the phone's own VPN and connection stand, a row each. */
export function wayHome(p: ThisPhone, { trouble }: Link): { k: string; v: string }[] {
  const heard = p.handshake
  const up = heard !== null && heard < STALE_SECS
  return [
    {
      k: 'VPN',
      v:
        trouble === 'offline' ? 'No network' : up ? 'Up' : heard === null ? 'Not up yet' : 'Silent',
    },
    { k: 'Last heard from home', v: heard === null ? DASH : `${duration(heard)} ago` },
    { k: 'Reports to your home', v: p.link === null ? DASH : (NODE_LINK[p.link] ?? p.link) },
    { k: 'Home', v: p.box },
    { k: 'Goes to', v: p.endpoint ?? DASH },
    { k: 'Its address there', v: p.address ?? DASH },
    ...(p.error === null ? [] : [{ k: 'Last error', v: p.error }]),
  ]
}
