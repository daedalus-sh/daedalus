import { useState } from 'react'
import { num } from '../../lib/format'
import { ceremonyArmed } from '../../lib/image-ceremony'
import type { QueueItem } from '../../lib/update-queue'
import { plain } from '../../lib/updates'
import { TypedConfirm } from '../armed-confirm'
import { useEsc } from '../esc'
import { Button } from '../ui/button'

/** What was ticked in the list, and the one button that moves it all: one change, one start. */
export function QueueBar({
  queue,
  nameOf,
  busy,
  refusal,
  onClear,
  onRun,
}: {
  queue: readonly QueueItem[]
  nameOf: (container: string) => string
  busy: boolean
  /** Why the last press did not start it. */
  refusal: string | null
  onClear: () => void
  onRun: (reviewed: QueueItem[]) => void
}) {
  const [asks, setAsks] = useState(false)
  const [typed, setTyped] = useState<Record<string, string>>({})
  useEsc(asks, () => setAsks(false))
  if (queue.length === 0) return null
  const careful = queue.filter((q) => q.ceremony !== null)
  const said = (q: QueueItem) => typed[q.container] ?? q.typed
  const armed = careful.every((q) => ceremonyArmed(q.container, q.ceremony, said(q)))
  const n = queue.length
  return (
    <section
      aria-label="Chosen updates"
      className="sticky bottom-4 z-20 mt-8 flex flex-col gap-4 rounded-[14px] bg-popover px-5 py-4 shadow-float max-rail:bottom-[calc(72px+env(safe-area-inset-bottom))]"
    >
      {asks && (
        <ul className="m-0 flex max-h-[40vh] list-none flex-col gap-4 overflow-y-auto p-0 text-body">
          {careful.map((q) => (
            <li key={q.container} className="flex flex-col gap-2">
              <p className="m-0">
                <b className="font-semibold">{`${nameOf(q.container)}${q.toTag === null ? '' : ` ${plain(q.toTag)}`}: `}</b>
                {q.ceremony}.
              </p>
              <TypedConfirm
                name={q.container}
                value={said(q)}
                onChange={(v) => setTyped((t) => ({ ...t, [q.container]: v }))}
              />
            </li>
          ))}
        </ul>
      )}
      {refusal !== null && (
        <p role="alert" className="m-0 text-danger-ink text-ui">
          {refusal}
        </p>
      )}
      <div className="flex flex-wrap items-center gap-x-4 gap-y-3">
        <p className="m-0 min-w-0 flex-1 basis-56 text-ui text-muted-foreground">
          <b className="block font-semibold text-body text-foreground">{`${num(n)} chosen`}</b>
          {n === 1
            ? 'If it does not come up well, it goes back.'
            : 'They start together. If one does not come up well, all go back.'}
        </p>
        <div className="flex gap-2">
          <Button
            type="button"
            variant="outline"
            onClick={() => {
              setAsks(false)
              onClear()
            }}
            disabled={busy}
          >
            Clear
          </Button>
          <Button
            type="button"
            disabled={busy || (asks && !armed)}
            onClick={() => {
              if (!armed) setAsks(true)
              else onRun(queue.map((q) => ({ ...q, typed: said(q) })))
            }}
          >
            {busy ? 'Another update runs' : `Update ${num(n)}`}
          </Button>
        </div>
      </div>
    </section>
  )
}
