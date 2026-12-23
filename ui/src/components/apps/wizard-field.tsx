import { useId } from 'react'
import { Input } from '../ui/input'
import { SettingRow } from './setting-row'

/** Words to type in a form that is sent as a whole: a setting's row that saves nothing by itself. */
export function WizardField({
  label,
  hint,
  value,
  placeholder,
  error = null,
  onChange,
}: {
  label: string
  hint?: string
  value: string
  placeholder?: string
  /** Why it cannot be what is typed. */
  error?: string | null
  onChange: (v: string) => void
}) {
  const id = useId()
  return (
    <SettingRow name={label} help={hint} id={id}>
      <Input
        id={id}
        className="w-[280px] @max-[34rem]/board:w-full"
        value={value}
        placeholder={placeholder}
        spellCheck={false}
        aria-invalid={error !== null}
        onChange={(e) => onChange(e.target.value)}
      />
      {error !== null && (
        <p role="alert" className="mt-1.5 mb-0 max-w-[280px] text-danger-ink text-ui">
          {error}
        </p>
      )}
    </SettingRow>
  )
}
