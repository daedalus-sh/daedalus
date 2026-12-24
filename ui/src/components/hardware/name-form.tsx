import { useId, useRef, useState } from 'react'
import { factsError, factsText, readFacts } from '../../lib/hardware/facts-text'
import { namedBy } from '../../lib/hardware/parts'
import type { Piece } from '../../lib/hardware/piece'
import { savePartFn } from '../../server/parts'
import { TextField } from '../settings/parts'
import { ERROR_NOTE } from '../settings/shared'
import { Button } from '../ui/button'
import { Textarea } from '../ui/textarea'
import { useAction } from '../use-action'

/** What a part is called and what is known of it, in the person's words. */
export function NameForm({
  p,
  fresh,
  onSaved,
  onCancel,
}: {
  p: Piece
  /** One more of its kind, with nothing said of it yet. */
  fresh: boolean
  onSaved: (id: string) => Promise<unknown>
  onCancel: () => void
}) {
  const of = fresh ? null : p.part
  const [name, setName] = useState(fresh ? '' : p.name)
  const [facts, setFacts] = useState(of === null ? '' : factsText(of.detail, of.specs))
  const { run, busy, error } = useAction()
  const field = useId()
  // Made already, when only what came after it was refused: a second press must not make another.
  const made = useRef<string | null>(null)
  const read = readFacts(facts)
  const wrong = factsError(read)
  const save = () =>
    run(async () => {
      const { id } = await savePartFn({
        data: {
          id: made.current ?? of?.id ?? null,
          kind: p.kind,
          name: name.replace(/\s+/g, ' ').trim(),
          ...read,
          match: fresh ? [] : (of?.match ?? namedBy(p.said)),
        },
      })
      made.current = id
      await onSaved(id)
    })
  return (
    <form
      className="grid gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        if (name.trim() !== '' && wrong === null && !busy) save()
      }}
    >
      <TextField label="Name" value={name} onValue={setName} maxLength={80} />
      <div className="flex flex-col gap-1.5 text-left">
        <label htmlFor={field} className="text-ui font-semibold">
          What you know of it
        </label>
        <Textarea
          id={field}
          value={facts}
          rows={3}
          spellCheck={false}
          placeholder={HINT[p.kind] ?? 'Bought: May 2025'}
          aria-invalid={wrong !== null}
          onChange={(e) => setFacts(e.target.value)}
        />
        <span className="text-note text-muted-foreground">One a line, if you like.</span>
      </div>
      {(wrong ?? error) !== null && (
        <p role="alert" className={ERROR_NOTE}>
          {wrong ?? error}
        </p>
      )}
      <div className="flex justify-end gap-2">
        <Button type="button" variant="ghost" onClick={onCancel}>
          Cancel
        </Button>
        <Button
          type="submit"
          disabled={busy || name.trim() === '' || wrong !== null}
          aria-busy={busy}
        >
          {busy ? 'Saving' : 'Save'}
        </Button>
      </div>
    </form>
  )
}

const HINT: Partial<Record<Piece['kind'], string>> = {
  case: 'Size: 286 × 300 × 228 mm',
  cooler: 'Height: 65 mm',
  psu: 'Power: 650 W',
  disk: 'Size: 16 TB',
  memory: 'Speed: 3200 MT/s',
}
