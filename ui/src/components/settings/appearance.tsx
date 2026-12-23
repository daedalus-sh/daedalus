import { cn } from '../../lib/cn'
import { PRESETS, type Scheme, type ThemeChoice, type ThemePreset } from '../../lib/theme'
import { Section } from '../viz'
import { NOTE_SHOWN, SECTIONS } from './shared'

// Settings › Appearance: light, dark or like the system, and the one colour. A press changes the page
// at once and is saved behind it: nothing here waits for Apply.

const LOOKS: { id: Scheme; label: string }[] = [
  { id: 'light', label: 'Light' },
  { id: 'dark', label: 'Dark' },
  { id: 'system', label: 'System' },
]

export function Appearance({
  value,
  saving,
  onChange,
}: {
  value: ThemeChoice
  saving: boolean
  onChange: (next: ThemeChoice) => void
}) {
  const preset = PRESETS.find((p) => p.id === value.presetId) ?? PRESETS[0]
  return (
    // Busy, not disabled, while it saves: another press is another choice.
    <div className={SECTIONS} aria-busy={saving}>
      <div
        className="grid max-w-[760px] grid-cols-3 items-start gap-5 max-rail:gap-3"
        data-place="settings/appearance#Colour"
      >
        {LOOKS.map((l) => {
          const on = value.scheme === l.id
          return (
            <button
              key={l.id}
              type="button"
              aria-pressed={on}
              onClick={() => onChange({ ...value, scheme: l.id })}
              className={cn(
                'group flex cursor-pointer flex-col items-stretch rounded-xl border-0 bg-transparent p-0 text-center text-body transition-colors duration-[120ms] hover:text-foreground',
                on ? 'font-semibold text-foreground' : 'text-muted-foreground',
              )}
            >
              <span
                className={cn(
                  'relative mb-2.5 block aspect-[1.58] overflow-hidden rounded-xl transition-shadow duration-[120ms] max-rail:aspect-[1.1]',
                  on
                    ? 'shadow-[0_0_0_2.5px_var(--foreground)]'
                    : 'shadow-[0_0_0_1px_var(--rim)] group-hover:shadow-[0_0_0_1px_var(--faint)]',
                )}
              >
                <Picture scheme={l.id === 'dark' ? 'dark' : 'light'} preset={preset} />
                {l.id === 'system' && <Picture scheme="dark" preset={preset} half />}
              </span>
              {l.label}
            </button>
          )
        })}
      </div>

      <Section title="Colour" place="settings/appearance#Tint">
        <div className="-ml-3.5 flex flex-wrap gap-x-6 gap-y-4 max-rail:gap-x-2">
          {PRESETS.map((p) => (
            <Tint
              key={p.id}
              preset={p}
              on={p.id === preset?.id}
              onPick={() => onChange({ ...value, presetId: p.id })}
            />
          ))}
        </div>
        <p className={cn(NOTE_SHOWN, 'mt-4')}>
          The main button and the charts take it. Everything else stays grey.
        </p>
      </Section>
    </div>
  )
}

/** This app, small, in the scheme it is about and not the one in force. */
function Picture({
  scheme,
  preset,
  half = false,
}: {
  scheme: 'light' | 'dark'
  preset: ThemePreset | undefined
  /** The right half of a picture that shows both. */
  half?: boolean
}) {
  const line = 'absolute left-[5%] h-1.5 w-[14%] rounded-full bg-lifted'
  const row = 'absolute left-[33%] h-2 w-[52%] rounded-full bg-raised'
  return (
    <span
      data-theme={scheme}
      aria-hidden="true"
      className={cn('absolute inset-0 bg-(--sidebar)', half && '[clip-path:inset(0_0_0_50%)]')}
    >
      <span className={cn(line, 'top-[20%]')} />
      <span className={cn(line, 'top-[31%]')} />
      <span className={cn(line, 'top-[42%]')} />
      <span className="absolute top-[6%] right-0 bottom-0 left-[26%] rounded-tl-lg bg-background" />
      <span
        className="absolute top-[18%] left-[33%] h-3 w-[24%] rounded-full"
        style={{ background: preset?.[scheme].primary }}
      />
      <span className={cn(row, 'top-[42%]')} />
      <span className={cn(row, 'top-[56%]')} />
      <span className={cn(row, 'top-[70%] w-[38%]')} />
    </span>
  )
}

/** One colour: its two halves are what it is in the light and in the dark. */
function Tint({ preset, on, onPick }: { preset: ThemePreset; on: boolean; onPick: () => void }) {
  return (
    <button
      type="button"
      aria-pressed={on}
      onClick={onPick}
      className={cn(
        'flex w-18 cursor-pointer flex-col items-center gap-2 rounded-xl border-0 bg-transparent p-0 pt-1 text-ui',
        on ? 'font-semibold text-foreground' : 'text-muted-foreground hover:text-foreground',
      )}
    >
      <span
        className={cn(
          'size-11 rounded-full transition-shadow duration-[120ms]',
          on
            ? 'shadow-[0_0_0_3px_var(--background),0_0_0_5px_var(--foreground)]'
            : 'shadow-[inset_0_0_0_1px_var(--rim)]',
        )}
        style={{
          background: `linear-gradient(90deg, ${preset.light.primary} 50%, ${preset.dark.primary} 50%)`,
        }}
      />
      {preset.label}
    </button>
  )
}
