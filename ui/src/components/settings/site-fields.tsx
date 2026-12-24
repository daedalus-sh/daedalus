import { type ChangeEvent, type KeyboardEvent, type ReactNode, useId, useState } from 'react'
import type { SiteEdit, SiteField } from '../../core/site'
import { cn } from '../../lib/cn'
import { useShown } from '../../lib/shown'
import { getSiteField, parseUpstreams } from '../../lib/site-fields'
import { saveSiteEditFn } from '../../server/site'

import { Alert, AlertDescription } from '../ui/alert'
import { Field, FieldError } from '../ui/field'
import { FIELD, Input } from '../ui/input'
import { Picker, type PickerGroup } from '../ui/picker'
import { Switch } from '../ui/switch'
import { Textarea } from '../ui/textarea'
import { useAction } from '../use-action'

import { ASIDE } from './shared'

// The settings that live in site.json. Each shows the value an Apply would write and saves on blur,
// Enter or choice, one field at a time; the server refuses a bad one and its reason stands under the
// box. While it differs from what is committed the row says what it was; setting it back undoes it.

/** Every control of a settings row has this one width; on a phone, all there is. */
const BOX = 'w-80 max-w-full max-rail:w-full'

function useSiteSave() {
  // `refused` is why the server refused — a type the decoder would not take.
  // Distinct from the local validator, which answers before a request is made.
  const { run, busy: saving, error: refused, clear } = useAction()
  const save = (patch: Partial<Record<SiteField, unknown>>) => {
    run(() => saveSiteEditFn({ data: patch }))
  }
  return { save, saving, refused, clear }
}

function show(v: unknown): string {
  if (v === null || v === undefined || v === '') return 'not set'
  if (Array.isArray(v)) return v.map(String).join(', ')
  if (typeof v === 'boolean') return v ? 'on' : 'off'
  return String(v)
}

/** The value in the site files, while this one waits for Apply. */
function Provenance({
  edit,
  field,
  say = show,
}: {
  edit: SiteEdit
  field: SiteField
  say?: ((v: unknown) => string) | undefined
}) {
  if (edit.committed === null || !edit.changes.includes(field)) return null
  return (
    <span className={ASIDE}>Was {say(getSiteField(edit.committed, field))}. Waits for Apply.</span>
  )
}

function Control({
  edit,
  field,
  say,
  error,
  saving,
  children,
}: {
  edit: SiteEdit
  field: SiteField
  error: string | null
  saving: boolean
  /** How a value of this field is said. */
  say?: (v: unknown) => string
  children: ReactNode
}) {
  return (
    <Field invalid={error !== null} className="w-full min-w-0 max-w-full items-start gap-1">
      <div className="flex min-w-0 max-w-full flex-wrap items-center gap-2">
        {children}
        {saving && <span className={ASIDE}>Saving…</span>}
      </div>
      <Provenance edit={edit} field={field} say={say} />
      {error !== null && <FieldError className="max-w-[24rem] text-note">{error}</FieldError>}
    </Field>
  )
}

type TextProps = {
  edit: SiteEdit
  field: SiteField
  /** The row's label, for the input's accessible name. */
  label: string
  /** Returns an operator-facing reason, or null when the value is usable. */
  validate?: (v: string) => string | null
  /** An empty box saves `null` rather than `""` (interface, gateway). */
  nullable?: boolean
  className?: string
  /** What a blank box stands for. */
  placeholder?: string
  /** The end of the value that is not a choice, inside the box. */
  suffix?: string
}

/** A string field. Saves on blur or Enter; Escape puts the desired value back. */
export function SiteText(props: TextProps) {
  const value = getSiteField(props.edit.desired, props.field)
  const text = value === null || value === undefined ? '' : String(value)
  return <TextInner {...props} value={text} />
}

/**
 * What is typed, over the value the document holds: a save or a revert brings the box in line with
 * it, and a refused save, where the value stays, keeps what was typed so it can be fixed.
 */
function useDraft(value: string) {
  const [draft, setDraft] = useState(value)
  const [of, setOf] = useState(value)
  if (of !== value) {
    setOf(value)
    setDraft(value)
  }
  return [draft, setDraft] as const
}

function TextInner({
  edit,
  field,
  label,
  validate,
  nullable,
  className,
  placeholder,
  suffix,
  value,
}: TextProps & { value: string }) {
  const id = useId()
  const { save, saving, refused, clear } = useSiteSave()
  const [draft, setDraft] = useDraft(value)
  const local = validate === undefined ? null : validate(draft)
  const error = local ?? refused
  const commit = () => {
    // A rejected value stays in the box rather than being saved or silently
    // reverted — the operator can see what they typed and fix it.
    if (local !== null || saving) return
    const v = draft.trim()
    if (v === value) return
    save({ [field]: nullable === true && v === '' ? null : v })
  }
  const input = {
    id,
    type: 'text',
    'aria-label': label,
    value: draft,
    disabled: edit.committed === null,
    'aria-invalid': error !== null,
    onChange: (e: ChangeEvent<HTMLInputElement>) => setDraft(e.target.value),
    onBlur: commit,
    onKeyDown: (e: KeyboardEvent<HTMLInputElement>) => {
      if (e.key === 'Enter') commit()
      if (e.key === 'Escape' && draft !== value) {
        e.preventDefault()
        setDraft(value)
        clear()
      }
    },
  }
  return (
    <Control edit={edit} field={field} error={error} saving={saving}>
      {suffix === undefined ? (
        <Input {...input} placeholder={placeholder} className={cn(BOX, className)} />
      ) : (
        <label
          htmlFor={id}
          className={cn(
            FIELD,
            BOX,
            'flex h-9 cursor-text items-center px-3 focus-within:shadow-[inset_0_0_0_2px_var(--ring)] max-rail:h-11',
            error !== null && 'shadow-[inset_0_0_0_1px_var(--danger)]',
            edit.committed === null && 'cursor-not-allowed opacity-50',
          )}
        >
          {/* As wide as what is in it, so that the end stands right after it. */}
          <span className="inline-grid min-w-[1ch] overflow-hidden">
            <span aria-hidden="true" className="invisible col-start-1 row-start-1 whitespace-pre">
              {draft}
            </span>
            <input
              {...input}
              size={1}
              spellCheck={false}
              autoCapitalize="none"
              className="col-start-1 row-start-1 w-full min-w-0 border-0 bg-transparent p-0 text-inherit outline-none focus-visible:outline-none"
            />
          </span>
          <span className="flex-none text-muted-foreground">{suffix}</span>
        </label>
      )}
    </Control>
  )
}

/** A boolean field. Saves on toggle. */
export function SiteSwitch({
  edit,
  field,
  label,
}: {
  edit: SiteEdit
  field: SiteField
  label: string
}) {
  const { save, saving, refused } = useSiteSave()
  const [checked, show] = useShown(
    getSiteField(edit.desired, field) === true,
    saving,
    refused !== null,
  )
  return (
    <Control edit={edit} field={field} error={refused} saving={saving}>
      <Switch
        aria-label={label}
        checked={checked}
        disabled={edit.committed === null || saving}
        onCheckedChange={(v) => {
          show(v)
          save({ [field]: v })
        }}
      />
    </Control>
  )
}

type ListProps = {
  edit: SiteEdit
  field: SiteField
  label: string
  validate?: (list: string[]) => string | null
}

/** A list field, one entry per line. Saves on blur (Enter is a new line). */
export function SiteList(props: ListProps) {
  const value = getSiteField(props.edit.desired, props.field)
  const list = Array.isArray(value) ? value.map(String) : []
  const text = list.join('\n')
  return <ListInner {...props} list={list} text={text} />
}

function ListInner({
  edit,
  field,
  label,
  validate,
  list,
  text,
}: ListProps & { list: string[]; text: string }) {
  const id = useId()
  const { save, saving, refused, clear } = useSiteSave()
  const [draft, setDraft] = useDraft(text)
  const parsed = parseUpstreams(draft)
  const local = validate === undefined ? null : validate(parsed)
  const error = local ?? refused
  const commit = () => {
    if (local !== null) return
    if (JSON.stringify(parsed) === JSON.stringify(list)) return
    save({ [field]: parsed })
  }
  return (
    <Control edit={edit} field={field} error={error} saving={saving}>
      <Textarea
        id={id}
        aria-label={label}
        className={cn(BOX, 'min-h-0 resize-none')}
        value={draft}
        disabled={edit.committed === null}
        aria-invalid={error !== null}
        rows={Math.max(2, parsed.length + 1)}
        onChange={(e) => {
          setDraft(e.target.value)
        }}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) e.currentTarget.blur()
          if (e.key === 'Escape' && draft !== text) {
            e.preventDefault()
            setDraft(text)
            clear()
          }
        }}
      />
    </Control>
  )
}

export type SelectGroupSpec = PickerGroup

type SelectProps = {
  edit: SiteEdit
  /** The field the trigger shows, and whose provenance the row carries. */
  field: SiteField
  label: string
  groups: SelectGroupSpec[]
  /**
   * The patch a choice saves; the field alone by default. The domain uses it
   * to carry its zone id in the same request, because the two are one fact.
   */
  patchFor?: (value: string) => Partial<Record<SiteField, unknown>>
  /** No list to choose from yet, or none could be read. */
  disabled?: boolean
}

/** A closed list. Saves on choice. */
export function SiteSelect({ edit, field, label, groups, patchFor, disabled }: SelectProps) {
  const value = getSiteField(edit.desired, field)
  const current = typeof value === 'string' ? value : ''
  const say = (v: unknown) =>
    groups.flatMap((g) => g.options).find((o) => o.value === v)?.label ?? show(v)
  const { save, saving, refused } = useSiteSave()
  return (
    <Control edit={edit} field={field} error={refused} saving={saving} say={say}>
      <Picker
        value={current}
        options={groups}
        aria-label={label}
        className={BOX}
        busy={saving}
        failed={refused !== null}
        disabled={edit.committed === null || saving || disabled === true}
        onChange={(v) => {
          save(patchFor === undefined ? { [field]: v } : patchFor(v))
        }}
      />
    </Control>
  )
}

/** Shown on the editable tabs while site.json does not exist yet. */
export function SiteUnwritten({ edit }: { edit: SiteEdit }) {
  if (edit.committed !== null) return null
  return (
    <Alert variant="warning">
      <AlertDescription>
        <p className="m-0">
          What this server is has not been written down yet, so these cannot be changed. The first
          Apply writes it.
        </p>
      </AlertDescription>
    </Alert>
  )
}
