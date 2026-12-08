import { useEffect, useRef } from 'react'
import { CAPTION, FOOT } from '../../../components/tokens'
import { Board } from '../../../components/viz'
import type { AoeGame } from '../../../core/aoe/read'
import type { PlayerLine } from '../../../lib/aoe/analysis'

// The two drawings of an Age of Empires game: the game's own figures over
// its clock, and its map with every building placed (aoe-game.tsx lays the
// boards out).

/** The game's eight player colours, by `color_id`. */
const COLOURS = [
  '#3b82f6',
  '#ef4444',
  '#22c55e',
  '#eab308',
  '#14b8a6',
  '#a855f7',
  '#9ca3af',
  '#f97316',
]
export const colourOf = (p: { color: number }) => COLOURS[p.color] ?? '#9ca3af'

export function Dot({ p }: { p: { color: number } }) {
  return (
    <span
      className="inline-block size-2.5 flex-none rounded-full"
      style={{ background: colourOf(p) }}
    />
  )
}

/** Two or more series on one time axis, each in its player's colour. */
function Lines({
  series,
  clock,
  height = 120,
}: {
  series: { colour: string; points: { t: number; v: number }[] }[]
  clock: number
  height?: number
}) {
  const w = 600
  const max = Math.max(1, ...series.flatMap((s) => s.points.map((p) => p.v)))
  const span = Math.max(clock, 1)
  return (
    <svg
      className="block w-full"
      viewBox={`0 0 ${String(w)} ${String(height)}`}
      preserveAspectRatio="none"
      style={{ height }}
      aria-hidden="true"
    >
      {series.map((s) => (
        <polyline
          key={s.colour}
          points={s.points
            .map(
              (p) =>
                `${((p.t / span) * w).toFixed(1)},${(height - 3 - (p.v / max) * (height - 6)).toFixed(1)}`,
            )
            .join(' ')}
          fill="none"
          stroke={s.colour}
          strokeWidth="1.6"
          vectorEffect="non-scaling-stroke"
        />
      ))}
    </svg>
  )
}

/** At most `n` points of a series, evenly taken: a long game has thousands. */
function thin<T>(points: T[], n = 300): T[] {
  if (points.length <= n) return points
  const step = points.length / n
  return Array.from({ length: n }, (_, i) => points[Math.floor(i * step)] as T)
}

export function EconomyBoard({ game }: { game: AoeGame }) {
  const a = game.analysis
  if (a.players.every((p) => p.series.length < 2)) return null
  const of = (pick: (s: PlayerLine['series'][number]) => number) =>
    a.players.map((p) => ({
      colour: colourOf(p),
      points: thin(p.series).map((s) => ({ t: s.t, v: pick(s) })),
    }))
  return (
    <Board
      title="Economy"
      span={6}
      aside={
        <span className="flex gap-3">
          {a.players.map((p) => (
            <span key={p.number} className="inline-flex items-center gap-1.5">
              <Dot p={p} />
              {p.name}
            </span>
          ))}
        </span>
      }
    >
      <p className={CAPTION}>Objects owned (units and buildings)</p>
      <Lines series={of((s) => s.objects)} clock={a.clock} />
      <p className={CAPTION}>Resources held, unspent</p>
      <Lines series={of((s) => s.resources)} clock={a.clock} height={80} />
      <p className={FOOT}>
        Objects owned is the closest thing a recording has to a score: it grows with villagers, army
        and buildings and falls with losses. A large unspent stockpile is the opposite of a lead:
        resources that are not working.
      </p>
    </Board>
  )
}

/** The map as the game's own minimap draws it, with every building placed. */
export function MapBoard({ game }: { game: AoeGame }) {
  const ref = useRef<HTMLCanvasElement>(null)
  const { width, height, terrain, palette } = game.map
  const sites = game.analysis.sites
  const players = game.analysis.players
  useEffect(() => {
    const canvas = ref.current
    const ctx = canvas?.getContext('2d')
    if (canvas == null || ctx == null || terrain === undefined) return
    const tiles = Uint8Array.from(atob(terrain), (c) => c.charCodeAt(0))
    const scale = 4
    // The game draws its map as a diamond: tile (x, y) sits at screen
    // (x + y, y - x), so the picture is twice as wide as tall.
    const side = width + height
    canvas.width = side * scale
    canvas.height = (side * scale) / 2
    ctx.clearRect(0, 0, canvas.width, canvas.height)
    const at = (x: number, y: number) =>
      [((x + y) * scale) / 1, ((y - x + width) * scale) / 2] as const
    for (let y = 0; y < height; y++) {
      for (let x = 0; x < width; x++) {
        const [sx, sy] = at(x, y)
        ctx.fillStyle = palette[tiles[y * width + x] ?? 0] ?? '#339727'
        ctx.fillRect(sx, sy, scale + 1, scale / 2 + 1)
      }
    }
    const colours = new Map(players.map((p) => [p.number, colourOf(p)]))
    for (const s of sites) {
      const [sx, sy] = at(s.x, s.y)
      ctx.fillStyle = colours.get(s.p) ?? '#fff'
      ctx.strokeStyle = 'rgba(0,0,0,0.75)'
      ctx.lineWidth = 1
      ctx.beginPath()
      ctx.rect(sx - 3, sy - 3, 6, 6)
      ctx.fill()
      ctx.stroke()
    }
  }, [terrain, palette, width, height, sites, players])
  if (terrain === undefined) return null
  return (
    <Board
      title="Map"
      span={6}
      aside={`${String(width)} × ${String(height)} · ${String(sites.length)} buildings placed`}
    >
      <canvas ref={ref} className="block h-auto w-full rounded-lg bg-black ring-1 ring-hairline" />
      <p className={FOOT}>
        The terrain the game generated, and a square wherever a player placed a building, in their
        colour. Both players' placements are in the recording, so this shows where the opponent
        built even where the fog hid it during the game.
      </p>
    </Board>
  )
}
