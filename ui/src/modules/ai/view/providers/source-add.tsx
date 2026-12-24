import { ChevronRightIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'
import { Out, TextField } from '../../../../components/settings/parts'
import { ERROR_NOTE } from '../../../../components/settings/shared'
import { AskDialog, DialogCancel, DialogFoot } from '../../../../components/settings/side-panel'
import { Button } from '../../../../components/ui/button'
import { useAction } from '../../../../components/use-action'
import { num } from '../../../../lib/format'
import type { Source, SourceFound, SourceKind } from '../../../../lib/providers/sources'
import { addSourceFn, checkSourceFn } from '../../../../server/sources'
import { type Choice, ModelChoice } from './model-choice'
import { SourceMark } from './source-mark'
import { infoOf, KINDS, nameFrom } from './sources'

// "Add a source": which one, its key, then its models. Nothing is kept before the last press, and the
// key is held here only until then.

export function AddSource({
  sources,
  onAdded,
}: {
  sources: readonly Source[]
  onAdded: (id: string) => Promise<void>
}) {
  const [open, setOpen] = useState(false)
  return (
    <>
      <Button variant="outline" onClick={() => setOpen(true)}>
        <PlusIcon />
        Add a source
      </Button>
      {open && (
        <AddDialog
          sources={sources}
          onClose={() => setOpen(false)}
          onAdded={async (id) => {
            await onAdded(id)
            setOpen(false)
          }}
        />
      )}
    </>
  )
}

function AddDialog({
  sources,
  onClose,
  onAdded,
}: {
  sources: readonly Source[]
  onClose: () => void
  onAdded: (id: string) => Promise<void>
}) {
  const [kind, setKind] = useState<SourceKind | null>(null)
  if (kind !== null)
    return (
      <AskDialog
        key={kind}
        title={kind === 'compatible' ? 'Add an address' : `Add ${infoOf(kind).name}`}
        onClose={onClose}
      >
        <SourceForm kind={kind} onBack={() => setKind(null)} onAdded={onAdded} />
      </AskDialog>
    )
  return (
    <AskDialog
      title="Add a source"
      detail="Models from outside the house, for the apps here to ask."
      onClose={onClose}
    >
      <ul className="-mx-3 -mb-2 m-0 list-none p-0">
        {KINDS.map((k) => {
          const here = sources.some((s) => s.id === k.id)
          return (
            <li key={k.kind}>
              <button
                type="button"
                disabled={here}
                onClick={() => setKind(k.kind)}
                className="flex min-h-[60px] w-full cursor-pointer items-center gap-3.5 rounded-xl border-0 bg-transparent px-3 py-2 text-left transition-colors duration-[120ms] hover:not-disabled:bg-raised active:not-disabled:bg-press disabled:cursor-default disabled:opacity-50"
              >
                <SourceMark kind={k.kind} tile className="size-9" />
                <span className="min-w-0 flex-1">
                  <span className="block font-semibold text-body text-foreground">{k.name}</span>
                  <span className="block text-muted-foreground text-ui">
                    {here ? 'Already here' : k.what}
                  </span>
                </span>
                {!here && (
                  <ChevronRightIcon aria-hidden="true" className="size-4 flex-none text-faint" />
                )}
              </button>
            </li>
          )
        })}
      </ul>
    </AskDialog>
  )
}

function SourceForm({
  kind,
  onBack,
  onAdded,
}: {
  kind: SourceKind
  onBack: () => void
  onAdded: (id: string) => Promise<void>
}) {
  const info = infoOf(kind)
  const own = kind === 'compatible'
  const [address, setAddress] = useState('')
  const [key, setKey] = useState('')
  const [name, setName] = useState(own ? '' : info.name)
  const [has, setHas] = useState<SourceFound | null>(null)
  const [choice, setChoice] = useState<Choice>({ every: true, chosen: new Set() })
  const { run, busy, error, clear } = useAction()
  const base = own ? address.trim() : null

  if (has === null)
    return (
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault()
          run(() => checkSourceFn({ data: { kind, base, key } }), {
            invalidate: false,
            onDone: (r) => {
              if (name === '') setName(nameFrom(address))
              setHas(r.value)
            },
          })
        }}
      >
        {own && (
          <TextField
            label="Address"
            type="url"
            inputMode="url"
            autoComplete="off"
            autoFocus
            placeholder="https://models.example.com/v1"
            value={address}
            onValue={setAddress}
          />
        )}
        <TextField
          label="Key"
          type="password"
          autoComplete="off"
          autoFocus={!own}
          value={key}
          onValue={setKey}
          hint={
            info.keys === null ? (
              'Leave it empty if it asks for none.'
            ) : (
              <>
                Make one at <Out href={info.keys.href}>{info.keys.at}</Out> and paste it here. It is
                never shown again.
              </>
            )
          }
        />
        {error !== null && (
          <p role="alert" className={ERROR_NOTE}>
            {error}
          </p>
        )}
        <DialogFoot>
          <Button type="button" variant="outline" onClick={onBack}>
            Back
          </Button>
          <Button type="submit" disabled={busy || (own ? base === '' : key.trim() === '')}>
            {busy ? 'Trying it' : 'Continue'}
          </Button>
        </DialogFoot>
      </form>
    )
  return (
    <form
      className="fade-in flex min-w-0 animate-in flex-col gap-4 duration-150"
      onSubmit={(e) => {
        e.preventDefault()
        const { every, chosen } = choice
        run(
          () =>
            addSourceFn({
              data: { kind, name, base: has.base, key, every, chosen: every ? [] : [...chosen] },
            }),
          { invalidate: false, onDone: (r) => onAdded(r.value.id) },
        )
      }}
    >
      <p className="m-0 -mt-2 text-body text-muted-foreground">
        {`It works, and has ${num(has.models.length)} ${has.models.length === 1 ? 'model' : 'models'}.`}
      </p>
      <TextField label="Name" autoComplete="off" maxLength={40} value={name} onValue={setName} />
      <ModelChoice
        kind={kind}
        models={has.models}
        value={choice}
        onValue={(v) => {
          clear()
          setChoice(v)
        }}
      />
      {error !== null && (
        <p role="alert" className={ERROR_NOTE}>
          {error}
        </p>
      )}
      <DialogFoot>
        <DialogCancel />
        <Button
          type="submit"
          disabled={busy || name.trim() === '' || (!choice.every && choice.chosen.size === 0)}
        >
          {busy ? 'Adding it' : 'Add'}
        </Button>
      </DialogFoot>
    </form>
  )
}
