import { ChevronDownIcon, ChevronUpIcon, XIcon } from 'lucide-react'
import { Dialog } from 'radix-ui'
import { type ReactNode, useEffect, useRef, useState } from 'react'
import { cn } from '../../lib/cn'
import { Button } from '../ui/button'
import { FACT } from '../viz'

// What a row opens: beside the page on a wide window, over it on a narrow one, a sheet from below on
// a phone. And the question a button asks before it does something, in the middle of the page.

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

const typing = (e: KeyboardEvent) =>
  e.target instanceof HTMLElement &&
  (e.target.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName))

export function SidePanel({
  over,
  face,
  title,
  detail,
  foot,
  onClose,
  onStep,
  children,
}: {
  /** What kind of thing this is, small over the title. */
  over: string
  face?: ReactNode
  title: ReactNode
  detail?: ReactNode
  foot?: ReactNode
  onClose: () => void
  /** To the row above or below: the arrows, and J and K. Left out when there is one row. */
  onStep?: ((by: 1 | -1) => void) | undefined
  children: ReactNode
}) {
  useEffect(() => {
    if (onStep === undefined) return
    const key = (e: KeyboardEvent) => {
      if (typing(e) || e.metaKey || e.ctrlKey || e.altKey) return
      if (e.key === 'j') onStep(1)
      else if (e.key === 'k') onStep(-1)
      else return
      e.preventDefault()
    }
    document.addEventListener('keydown', key)
    return () => document.removeEventListener('keydown', key)
  }, [onStep])
  const leaving = useLeaving(onClose)
  return (
    <Dialog.Root {...leaving} modal={false}>
      <Dialog.Portal>
        <Dialog.Close
          aria-label="Close"
          tabIndex={-1}
          className="fade-in fixed inset-0 z-[41] hidden animate-in border-0 bg-veil duration-[180ms] max-rail:block"
        />
        <Dialog.Content
          data-side-panel=""
          aria-describedby={undefined}
          // The page stays usable beside it: only the close button, Esc and the veil close it.
          onInteractOutside={(e) => e.preventDefault()}
          onOpenAutoFocus={(e) => e.preventDefault()}
          className={cn(
            'fixed top-2.5 right-2.5 z-[41] flex max-h-[calc(100dvh-20px)] min-h-[min(420px,calc(100dvh-20px))] w-[440px] flex-col rounded-[14px] bg-popover text-foreground shadow-float outline-none max-[62.5rem]:w-[400px]',
            'slide-in-from-right-4 fade-in animate-in duration-[180ms] ease-(--glide)',
            LEAVES,
            'data-[state=closed]:slide-out-to-right-4 max-rail:data-[state=closed]:slide-out-to-right-0 max-rail:data-[state=closed]:slide-out-to-bottom-6',
            'max-rail:slide-in-from-bottom-6 max-rail:slide-in-from-right-0 max-rail:inset-x-0 max-rail:top-auto max-rail:bottom-0 max-rail:max-h-[86dvh] max-rail:min-h-0 max-rail:w-auto max-rail:rounded-b-none max-rail:rounded-t-[18px]',
          )}
        >
          <div className="flex flex-none items-center gap-0.5 pt-2.5 pr-2.5 pl-5">
            <span className="mr-auto text-ui text-muted-foreground">{over}</span>
            {onStep !== undefined && (
              <>
                <Icon label="The one before" onClick={() => onStep(-1)}>
                  <ChevronUpIcon />
                </Icon>
                <Icon label="The next one" onClick={() => onStep(1)}>
                  <ChevronDownIcon />
                </Icon>
              </>
            )}
            <Icon label="Close" onClick={() => leaving.onOpenChange(false)}>
              <XIcon />
            </Icon>
          </div>
          <div className="@container/table min-h-0 flex-1 overflow-y-auto px-5 pt-1 pb-6 [scrollbar-width:thin]">
            <div className="mb-4 flex items-center gap-3.5">
              {face}
              <div className="min-w-0">
                <Dialog.Title className="m-0 text-section [overflow-wrap:anywhere]">
                  {title}
                </Dialog.Title>
                {detail !== undefined && (
                  <p className="m-0 mt-0.5 text-ui text-muted-foreground">{detail}</p>
                )}
              </div>
            </div>
            {children}
          </div>
          {foot !== undefined && (
            <div className="flex flex-none flex-wrap gap-2 border-border border-t px-5 py-3 max-rail:pb-[calc(16px+env(safe-area-inset-bottom))] max-rail:[&>*]:flex-1">
              {foot}
            </div>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}

function Icon({
  label,
  onClick,
  children,
}: {
  label: string
  onClick: () => void
  children: ReactNode
}) {
  return (
    <Button variant="ghost" size="icon-sm" aria-label={label} title={label} onClick={onClick}>
      {children}
    </Button>
  )
}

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

/** A question in the middle of the page: a form, or what a red button costs. */
export function AskDialog({
  title,
  detail,
  onClose,
  children,
}: {
  title: string
  detail?: ReactNode
  onClose: () => void
  children: ReactNode
}) {
  const leaving = useLeaving(onClose)
  return (
    <Dialog.Root {...leaving}>
      <Dialog.Portal>
        <Dialog.Overlay
          className={cn('fade-in fixed inset-0 z-[44] animate-in bg-veil duration-150', LEAVES)}
        />
        <Dialog.Content
          {...(detail === undefined ? { 'aria-describedby': undefined } : {})}
          className={cn(
            'fade-in zoom-in-[0.98] ease-(--glide) max-rail:zoom-in-100 max-rail:slide-in-from-bottom-6 fixed top-1/2 left-1/2 z-[45] max-h-[88dvh] w-[min(92vw,27rem)] -translate-x-1/2 -translate-y-1/2 animate-in overflow-y-auto rounded-2xl bg-popover p-6 text-foreground shadow-float outline-none duration-150',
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
