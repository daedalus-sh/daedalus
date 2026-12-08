// Parts of the game's picture (core/league/screen.ts), cut for a reader that
// sees images at a limited size: the whole screen scaled down says where the
// fight is, but the minimap and the ability bar are only legible cut out at
// the window's own resolution. Decoding a 3440 × 1440 JPEG in JavaScript
// takes a few hundred milliseconds, so the newest decoded picture is kept
// and its other views are cut from it.

import jpeg from 'jpeg-js'
import type { Screen } from './screen'

export const VIEWS = ['full', 'minimap', 'hud', 'scores'] as const
export type View = (typeof VIEWS)[number]

/** A rectangle in fractions of the window: left, top, right, bottom. */
export type Region = [number, number, number, number]

/** The widest a picture is sent; wider ones are scaled down by a whole factor. */
const MAX_WIDTH = 1720
const QUALITY = 82

type Pixels = { width: number; height: number; data: Uint8Array }

const SLOT = Symbol.for('daedalus.league.picture')
const holder = globalThis as unknown as Record<symbol, { at: string; px: Pixels } | undefined>

function pixels(s: Screen): Pixels {
  const kept = holder[SLOT]
  if (kept !== undefined && kept.at === s.at) return kept.px
  const px = jpeg.decode(Buffer.from(s.data, 'base64'), {
    useTArray: true,
    formatAsRGBA: true,
    maxResolutionInMP: 40,
    maxMemoryUsageInMB: 768,
  })
  holder[SLOT] = { at: s.at, px }
  return px
}

/**
 * Where a named view is, for the HUD the game draws by default: the minimap
 * in the bottom corner (its size follows the player's own setting, `scale`;
 * `flipped` puts it on the left), the ability bar bottom centre, the score
 * strip top right. Each is cut with room to spare, since the HUD's scale
 * moves the edges.
 */
export function regionOf(
  view: Exclude<View, 'full'>,
  w: number,
  h: number,
  hud: { minimapScale: number | null; flipped: boolean },
): Region {
  if (view === 'minimap') {
    const side = Math.min(0.6, Math.max(0.2, 0.17 * (hud.minimapScale ?? 1) + 0.05)) * h
    const fx = side / w
    return hud.flipped ? [0, 1 - side / h, fx, 1] : [1 - fx, 1 - side / h, 1, 1]
  }
  if (view === 'hud') {
    const half = Math.min(w, h * 1.15) / w / 2
    return [0.5 - half, 0.78, 0.5 + half, 1]
  }
  const fx = Math.min(w, h * 0.75) / w
  return [1 - fx, 0, 1, 0.32]
}

/** `region` of the picture as a JPEG, scaled down when wider than `MAX_WIDTH`. */
export function cut(
  s: Screen,
  region: Region | null,
): { width: number; height: number; data: string } {
  const px = pixels(s)
  const clamp = (v: number) => Math.min(1, Math.max(0, v))
  const [l, t, r, b] = (region ?? [0, 0, 1, 1]).map(clamp) as Region
  const x0 = Math.floor(Math.min(l, r) * px.width)
  const y0 = Math.floor(Math.min(t, b) * px.height)
  const sw = Math.max(1, Math.floor(Math.abs(r - l) * px.width))
  const sh = Math.max(1, Math.floor(Math.abs(b - t) * px.height))
  const f = Math.max(1, Math.ceil(sw / MAX_WIDTH))
  const width = Math.max(1, Math.floor(sw / f))
  const height = Math.max(1, Math.floor(sh / f))
  const out = new Uint8Array(width * height * 4)
  const n = f * f
  // A box filter: each output pixel is the mean of its f × f source pixels.
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      let rr = 0
      let gg = 0
      let bb = 0
      for (let dy = 0; dy < f; dy++) {
        let i = ((y0 + y * f + dy) * px.width + x0 + x * f) * 4
        for (let dx = 0; dx < f; dx++) {
          rr += px.data[i] as number
          gg += px.data[i + 1] as number
          bb += px.data[i + 2] as number
          i += 4
        }
      }
      const o = (y * width + x) * 4
      out[o] = rr / n
      out[o + 1] = gg / n
      out[o + 2] = bb / n
      out[o + 3] = 255
    }
  }
  const enc = jpeg.encode({ data: out, width, height }, QUALITY)
  return { width, height, data: Buffer.from(enc.data).toString('base64') }
}
