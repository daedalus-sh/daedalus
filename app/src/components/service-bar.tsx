import { Segmented } from './controls'
import type { Tone } from './viz'

/**
 * A tri-state health as a dot tone.
 *
 * `null` is "could not be read", which is grey — deliberately not the same
 * claim as down, and the state a service lands in when the thing that would
 * answer for it is itself unreachable.
 */
export function tone(ok: boolean | null): Tone | null {
  return ok === null ? null : ok ? 'ok' : 'bad'
}

/** The switch above a tab that holds more than one service. */
export function ServiceBar<T extends string>({
  value,
  onChange,
  options,
}: {
  value: T
  onChange: (v: T) => void
  options: { value: T; label: string; dot?: Tone | null }[]
}) {
  return (
    // The switch is always on the right, whether or not anything sits to its
    // left — `ml-auto` on the last child does both cases, where `justify-between`
    // would park a lone child at the start.
    <div className="mt-6 mb-5 flex flex-wrap items-center gap-4 [&>*:last-child]:ml-auto">
      <Segmented value={value} onChange={onChange} options={options} label="Service" />
    </div>
  )
}
