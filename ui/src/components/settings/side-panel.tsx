import { Dialog } from 'radix-ui'
import { type ReactNode, useEffect, useRef, useState } from 'react'
import { cn } from '../../lib/cn'
import { Button } from '../ui/button'
import { FACT } from '../viz'

// What is inside a panel of Settings, and the question a button asks before it does something, in the middle of the page.

/** Shut at once, gone once it has left the screen: only then is `onClose` told. */
function useLeaving(onClose: () => void) {
  const [open, setOpen] = useState(true)
  const close = useRef(onClose)
  close.current = onClose
  useEffect(() => {
    if (open) return
    const t = setTimeout(() => close.current(), 120)
    return () => clearTimeout(t)
  }, [open])
  return { open, onOpenChange: setOpen }
}

/** What is on its way out, for every layer of a panel or a question. */
const LEAVES =
  'data-[state=closed]:fade-out data-[state=closed]:animate-out data-[state=closed]:fill-mode-forwards data-[state=closed]:duration-[120ms]'

/** A group inside a panel. */
export function PanelPart({
  title,
  place,
  children,
}: {
  title?: string
  place?: string
  children: ReactNode
}) {
  return (
    <section data-place={place} className="mt-6 first:mt-0">
      {title !== undefined && <h3 className="m-0 mb-1.5 text-body font-semibold">{title}</h3>}
      <div>{children}</div>
    </section>
  )
}

/** Name left, value right. A long value goes under its name. */
export function PanelFacts({ rows }: { rows: { k: string; v: ReactNode }[] }) {
  return (
    <dl className="m-0">
      {rows.map((r) => (
        <div key={r.k} className={FACT}>
          <dt className="flex-none text-ui text-muted-foreground">{r.k}</dt>
          <dd className="m-0 ml-auto min-w-0 text-right text-ui [overflow-wrap:anywhere]">{r.v}</dd>
        </div>
      ))}
    </dl>
  )
}

/** A question in the middle of the page, over the panel that asks it too: a form, or what a red button costs. */
export function AskDialog({
  title,
  detail,
  stays = false,
  onClose,
  children,
}: {
  title: string
  detail?: ReactNode
  /** What it shows is not shown again: Escape and a press beside it do not close it. */
  stays?: boolean
  onClose: () => void
  children: ReactNode
}) {
  const leaving = useLeaving(onClose)
  // What was pressed to ask: the focus goes back to it, whatever the answer.
  const [asker] = useState(() => document.activeElement)
  const hold = stays ? (e: Event) => e.preventDefault() : undefined
  return (
    <Dialog.Root {...leaving}>
      <Dialog.Portal>
        <Dialog.Overlay
          className={cn('fade-in fixed inset-0 z-[74] animate-in bg-veil duration-150', LEAVES)}
        />
        <Dialog.Content
          {...(detail === undefined ? { 'aria-describedby': undefined } : {})}
          {...(hold === undefined ? {} : { onEscapeKeyDown: hold, onInteractOutside: hold })}
          onCloseAutoFocus={(e) => {
            e.preventDefault()
            if (asker instanceof HTMLElement && asker.isConnected) asker.focus()
          }}
          className={cn(
            'fade-in zoom-in-[0.98] ease-(--glide) max-rail:zoom-in-100 max-rail:slide-in-from-bottom-6 fixed top-1/2 left-1/2 z-[75] max-h-[88dvh] w-[min(92vw,27rem)] -translate-x-1/2 -translate-y-1/2 animate-in overflow-y-auto rounded-2xl bg-popover p-6 text-foreground shadow-float outline-none duration-150',
            LEAVES,
            'max-rail:top-auto max-rail:bottom-0 max-rail:w-full max-rail:translate-y-0 max-rail:rounded-b-none max-rail:pb-[calc(24px+env(safe-area-inset-bottom))]',
          )}
        >
          <Dialog.Title className="m-0 text-section">{title}</Dialog.Title>
          {detail !== undefined && (
            <Dialog.Description asChild>
              <div className="mt-1.5 text-body text-muted-foreground">{detail}</div>
            </Dialog.Description>
          )}
          <div className="mt-5 flex flex-col gap-4">{children}</div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}

/** The way out of a question. */
export const DialogCancel = () => (
  <Dialog.Close asChild>
    <Button type="button" variant="outline">
      Cancel
    </Button>
  </Dialog.Close>
)

/** The end of a dialog: the way out, then what it does. */
export function DialogFoot({ children }: { children: ReactNode }) {
  return <div className="mt-1 flex justify-end gap-2 max-rail:[&>*]:flex-1">{children}</div>
}
