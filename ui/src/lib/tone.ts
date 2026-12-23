/**
 * The verdicts a mark can carry, and the one way they become colour.
 *
 * A component sets `--tone` (a mark: a dot, a bar, a line) and `--tone-ink`
 * (the same verdict as words) on its root with `toneStyle(tone)`, and its
 * parts read them with `bg-(--tone)`, `text-(--tone-ink)`.
 *
 * Good is quiet: only a warning and a failure have a coloured word.
 */

import type { CSSProperties } from 'react'

export type Tone = 'accent' | 'ok' | 'warn' | 'bad' | 'info' | 'muted'

const TONES: Record<Tone, readonly [mark: string, ink: string]> = {
  accent: ['var(--chart-1)', 'var(--foreground)'],
  ok: ['var(--success)', 'var(--foreground)'],
  warn: ['var(--warning)', 'var(--warning-ink)'],
  bad: ['var(--danger)', 'var(--danger-ink)'],
  info: ['var(--chart-2)', 'var(--foreground)'],
  muted: ['var(--off)', 'var(--muted-foreground)'],
}

/** Inline, not a class: the scanner would need a rule per part and tone. */
export function toneStyle(tone: Tone, extra?: CSSProperties): CSSProperties {
  const [mark, ink] = TONES[tone]
  return { ...extra, ['--tone' as string]: mark, ['--tone-ink' as string]: ink }
}
