/**
 * Palettes: which ones ship, and how one becomes CSS.
 *
 * A palette colours the main button and the marks of a chart, for each of the
 * two schemes. Everything else is theme.css, whatever the palette.
 */

const SCHEMES = ['light', 'dark', 'system'] as const
export type Scheme = (typeof SCHEMES)[number]

export function isScheme(v: unknown): v is Scheme {
  return typeof v === 'string' && (SCHEMES as readonly string[]).includes(v)
}

type ThemeVars = { primary: string; 'primary-foreground': string; 'chart-1': string }

export type ThemePreset = {
  id: string
  label: string
  light: ThemeVars
  dark: ThemeVars
}

const colour = (mark: string, ink: string): ThemeVars => ({
  primary: mark,
  'primary-foreground': ink,
  'chart-1': mark,
})

/** The first is the default, and what an id nobody knows reads as. Its values
    are theme.css's, named so that its swatch shows them under any palette. */
const NEUTRAL: ThemePreset = {
  id: 'neutral',
  label: 'Neutral',
  light: { primary: '#18181a', 'primary-foreground': '#fff', 'chart-1': '#8f8f95' },
  dark: { primary: '#f1f1f2', 'primary-foreground': '#18181a', 'chart-1': '#8a8a91' },
}

export const PRESETS: readonly ThemePreset[] = [
  NEUTRAL,
  {
    id: 'clay',
    label: 'Clay',
    light: colour('#b4532f', '#fff'),
    dark: colour('#dd7a57', '#18181a'),
  },
  {
    id: 'cobalt',
    label: 'Cobalt',
    light: colour('#2f62d9', '#fff'),
    dark: colour('#6a9bff', '#18181a'),
  },
  {
    id: 'moss',
    label: 'Moss',
    light: colour('#2f7a4c', '#fff'),
    dark: colour('#6fbd8b', '#18181a'),
  },
]

export function presetById(id: string | undefined): ThemePreset {
  return PRESETS.find((p) => p.id === id) ?? NEUTRAL
}

export type ThemeChoice = {
  presetId: string
  scheme: Scheme
}

export const DEFAULT_THEME: ThemeChoice = { presetId: NEUTRAL.id, scheme: 'dark' }

function block(selector: string, vars: ThemeVars): string {
  const decls = Object.entries(vars).map(([k, v]) => `--${k}:${v};`)
  return `${selector}{${decls.join('')}}`
}

/** The palette as a stylesheet, for the document. Both schemes, because the
    boot script may resolve `system` to either before this is parsed. */
export function themeCss(preset: ThemePreset): string {
  return (
    block(":root,[data-theme='light']", preset.light) + block("[data-theme='dark']", preset.dark)
  )
}
