import { type ReactNode, useId, useRef, useState } from 'react'
import type { AppPatch } from '../../lib/apps/replies'
import { useShown } from '../../lib/shown'
import { saveApp } from '../../server/registry'
import { Input } from '../ui/input'
import { useAction } from '../use-action'

/** One setting of an app, saved by itself: it shows what was chosen at once, and why it was refused. */
export function Saved<T>({
  app,
  value,
  patch,
  children,
}: {
  app: string
  value: T
  patch: (v: T) => AppPatch
  children: (shown: T, save: (v: T) => void) => ReactNode
}) {
  const { run, busy, error } = useAction()
  const [shown, show] = useShown(value, busy, error !== null)
  return (
    <>
      {children(shown, (v) => {
        if (busy) return
        show(v)
        run(() => saveApp({ data: { name: app, patch: patch(v) } }))
      })}
      {error !== null && (
        <p role="alert" className="mt-1 mb-2.5 text-right text-danger-ink text-ui">
          Not saved. {error}
        </p>
      )}
    </>
  )
}

export const SETTING_ROW =
  'grid min-h-14 grid-cols-[minmax(0,1fr)_auto] items-center gap-x-6 gap-y-2 border-border border-b py-2.5 last:border-b-0 @max-[34rem]/board:grid-cols-1'

/** One setting: its name and what it does at the left, its control at the right. */
export function SettingRow({
  name,
  help,
  children,
  id,
}: {
  name: string
  help?: ReactNode
  children: ReactNode
  /** The control the name is a label of. */
  id?: string
}) {
  return (
    <div className={SETTING_ROW}>
      <div className="min-w-0">
        {id === undefined ? (
          <span className="font-semibold text-body">{name}</span>
        ) : (
          <label htmlFor={id} className="font-semibold text-body">
            {name}
          </label>
        )}
        {help !== undefined && (
          <p className="m-0 max-w-[34rem] text-balance text-muted-foreground text-ui">{help}</p>
        )}
      </div>
      <div className="min-w-0">{children}</div>
    </div>
  )
}

/** Words to type. Saved on Enter or when the field is left; Escape takes them back. */
export function TextRow({
  name,
  help,
  value,
  placeholder,
  disabled,
  wrong,
  wide = false,
  onSave,
}: {
  name: string
  help?: ReactNode
  value: string
  placeholder?: string
  disabled?: boolean
  /** Why what is typed cannot be saved. */
  wrong?: (v: string) => string | null
  /** A sentence, not a word. */
  wide?: boolean
  onSave: (v: string) => void
}) {
  const id = useId()
  const [draft, setDraft] = useState(value)
  // Saved, discarded or changed elsewhere: the field shows what is so now.
  const [over, setOver] = useState(value)
  if (over !== value) {
    setOver(value)
    setDraft(value)
  }
  const no = wrong?.(draft) ?? null
  const sent = useRef<string | null>(null)
  const save = () => {
    // What is wrong stays in the field, to be corrected.
    if (no !== null || draft === value) return
    sent.current = draft
    onSave(draft)
  }
  return (
    <SettingRow name={name} help={help} id={id}>
      <Input
        id={id}
        className={
          wide
            ? 'w-[420px] @max-[52rem]/page:w-[280px] @max-[34rem]/board:w-full'
            : 'w-[280px] @max-[34rem]/board:w-full'
        }
        value={draft}
        placeholder={placeholder}
        disabled={disabled}
        spellCheck={false}
        aria-invalid={no !== null}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => {
          // What was refused stays in the field, and is not sent again for only leaving it.
          if (draft !== sent.current) save()
        }}
        onKeyDown={(e) => {
          if (e.key === 'Enter') save()
          if (e.key === 'Escape') setDraft(value)
        }}
      />
      {no !== null && (
        <p role="alert" className="mt-1.5 mb-0 max-w-[280px] text-danger-ink text-ui">
          {no}
        </p>
      )}
    </SettingRow>
  )
}
