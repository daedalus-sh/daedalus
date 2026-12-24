import { CheckIcon } from 'lucide-react'
import { useMemo, useState } from 'react'
import { Segmented } from '../../../../components/controls'
import { Find } from '../../../../components/cut'
import { cn } from '../../../../lib/cn'
import { num } from '../../../../lib/format'
import type { SourceKind, SourceModel } from '../../../../lib/providers/sources'
import { found } from './sources'

// All of a source's models, or the ones that are pressed in its list.

/** As many as are drawn at once; the rest is found by typing. */
const DRAWN = 80

export type Choice = { every: boolean; chosen: ReadonlySet<string> }

export function ModelChoice({
  kind,
  models,
  value,
  onValue,
}: {
  kind: SourceKind
  models: readonly SourceModel[]
  value: Choice
  onValue: (v: Choice) => void
}) {
  const [find, setFind] = useState('')
  // The chosen ones stand first, as they were when the list opened: nothing moves under a press.
  const [first] = useState(value.chosen)
  const list = useMemo(
    () => [...models].sort((a, b) => Number(first.has(b.id)) - Number(first.has(a.id))),
    [models, first],
  )
  const hits = found(list, find)
  const press = (id: string) => {
    const chosen = new Set(value.chosen)
    if (!chosen.delete(id)) chosen.add(id)
    onValue({ every: false, chosen })
  }
  return (
    <div className="flex min-w-0 flex-col gap-3">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        <Segmented
          label="Which models"
          value={value.every ? 'all' : 'some'}
          onChange={(v) => onValue({ ...value, every: v === 'all' })}
          options={[
            { value: 'all', label: 'All models' },
            { value: 'some', label: 'Only some' },
          ]}
        />
        <span className="text-muted-foreground text-note tabular-nums" aria-live="polite">
          {value.every
            ? kind === 'compatible'
              ? `${num(models.length)} now`
              : `${num(models.length)} now, new ones too`
            : `${num(value.chosen.size)} chosen`}
        </span>
      </div>
      {!value.every && (
        <div className="fade-in flex min-w-0 animate-in flex-col gap-2 duration-150">
          <Find value={find} onChange={setFind} label="Find a model" className="w-full" />
          <ul
            aria-label="Models"
            className="-mx-2 m-0 h-[17rem] list-none overflow-y-auto overscroll-contain p-0 max-rail:h-[40dvh]"
          >
            {hits.slice(0, DRAWN).map((m) => (
              <li key={m.id}>
                <ModelLine model={m} on={value.chosen.has(m.id)} onPress={() => press(m.id)} />
              </li>
            ))}
            {hits.length === 0 && (
              <li className="px-2 py-3 text-muted-foreground text-ui">
                No model has that in its name
              </li>
            )}
            {hits.length > DRAWN && (
              <li className="px-2 py-3 text-muted-foreground text-note tabular-nums">
                {`${num(DRAWN)} of ${num(hits.length)}. Type to find the others.`}
              </li>
            )}
          </ul>
        </div>
      )}
    </div>
  )
}

function ModelLine({
  model: m,
  on,
  onPress,
}: {
  model: SourceModel
  on: boolean
  onPress: () => void
}) {
  return (
    // biome-ignore lint/a11y/useSemanticElements: the whole line is what is pressed, and it looks the part.
    <button
      type="button"
      role="checkbox"
      aria-checked={on}
      onClick={onPress}
      className="flex min-h-11 w-full cursor-pointer items-center gap-3 rounded-lg border-0 bg-transparent px-2 py-1 text-left transition-colors duration-[120ms] hover:bg-raised active:bg-press"
    >
      <span
        aria-hidden="true"
        className={cn(
          'grid size-[18px] flex-none place-items-center rounded-[6px] transition-colors duration-[120ms]',
          on
            ? 'bg-primary text-primary-foreground'
            : 'text-transparent shadow-[inset_0_0_0_1.5px_var(--input)]',
        )}
      >
        <CheckIcon className="size-3" strokeWidth={3} />
      </span>
      <span className="min-w-0 flex-1 leading-[1.35]">
        <span className="block truncate font-medium text-foreground text-ui">{m.name}</span>
        {m.name !== m.id && (
          <span className="block truncate text-muted-foreground text-note">{m.id}</span>
        )}
      </span>
    </button>
  )
}
