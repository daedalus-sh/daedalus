// The newest picture of each machine's game window, in memory only
// (agent/src/node/league/screen/): League of Legends (`window` "game") or
// Age of Empires II ("aoe"); a reader asks for its own game's: the parts of one picture arrive as
// `nodes.screen` events, in order, and are put together here. Nothing is
// written anywhere — a picture is worth seeing for seconds, and the next one
// replaces it; a restart starts with none.

import type { ScreenPart } from '../../host/controller/generated'

export type Screen = {
  at: string
  width: number
  height: number
  window: string
  /** The JPEG, base64. */
  data: string
}

type Gathering = { id: number; parts: number; data: string[] }
type NodeScreens = { gathering: Gathering | null; latest: Screen | null }

const SLOT = Symbol.for('daedalus.league.screen')
const holder = globalThis as unknown as Record<symbol, Map<string, NodeScreens> | undefined>
function nodes(): Map<string, NodeScreens> {
  let m = holder[SLOT]
  if (m === undefined) {
    m = new Map()
    holder[SLOT] = m
  }
  return m
}

/** One part (host/controller/client.ts calls this per event). Never throws. */
export function takePart(node: string, p: ScreenPart): void {
  const all = nodes()
  let n = all.get(node)
  if (n === undefined) {
    n = { gathering: null, latest: null }
    all.set(node, n)
  }
  const g = n.gathering
  if (p.part === 0 || g === null || g.id !== p.id || g.parts !== p.parts) {
    n.gathering = p.part === 0 ? { id: p.id, parts: p.parts, data: [] } : null
  }
  const cur = n.gathering
  // A part out of order drops the picture; the next one is five seconds away.
  if (cur === null || cur.data.length !== p.part) {
    n.gathering = null
    return
  }
  cur.data.push(p.data)
  if (cur.data.length === cur.parts) {
    n.latest = {
      at: p.at,
      width: p.width,
      height: p.height,
      window: p.window,
      data: cur.data.join(''),
    }
    n.gathering = null
  }
}

/** Which game a picture shows, by its `window`. */
export type Game = 'game' | 'aoe'

function latestOf(node: string, game: Game): Screen | null {
  const s = nodes().get(node)?.latest ?? null
  return s !== null && s.window === game ? s : null
}

/** A machine's newest picture of `game`, without its bytes. */
export function screenMeta(node: string, game: Game): Omit<Screen, 'data'> | null {
  const s = latestOf(node, game)
  if (s === null) return null
  return { at: s.at, width: s.width, height: s.height, window: s.window }
}

/** A machine's newest picture of `game` when it is not the one taken at `since`. */
export function screenSince(node: string, since: string | null, game: Game): Screen | null {
  const s = latestOf(node, game)
  return s === null || s.at === since ? null : s
}
