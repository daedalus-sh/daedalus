import { ChevronDownIcon, ChevronUpIcon, XIcon } from 'lucide-react'
import { Dialog } from 'radix-ui'
import { type ReactNode, useEffect, useLayoutEffect, useRef } from 'react'
import { cn } from '../../lib/cn'
import { Button } from '../ui/button'
import { useBackTo } from '../use-armed'

/** On its way out for this long, however it was closed. */
const OUT_MS = 120

/**
 * A copy of what just closed, leaving. Whoever holds the panel drops it at once, with a second press
 * on its row or by going to another page, so nothing of its own is left to move.
 */
function useLeaving() {
  const veil = useRef<HTMLButtonElement>(null)
  const box = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => {
    const were = [veil.current, box.current].filter((x) => x !== null)
    return () => {
      if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return
      const scrolled = box.current?.querySelector('[data-scroll]')?.scrollTop ?? 0
      const ghosts = were.map((x) => {
        const g = x.cloneNode(true) as HTMLElement
        g.removeAttribute('data-side-panel')
        g.removeAttribute('role')
        g.dataset.state = 'closed'
        g.inert = true
        return g
      })
      requestAnimationFrame(() => {
        // Another row took its place: nothing leaves.
        if (document.querySelector('[data-side-panel]') !== null) return
        document.body.append(...ghosts)
        ghosts.at(-1)?.querySelector('[data-scroll]')?.scrollTo(0, scrolled)
        setTimeout(() => {
          for (const g of ghosts) g.remove()
        }, OUT_MS)
      })
    }
  }, [])
  return { veil, box }
}

const LEAVES =
  'data-[state=closed]:fade-out data-[state=closed]:animate-out data-[state=closed]:fill-mode-forwards data-[state=closed]:duration-[120ms]'

/**
 * One thing beside its list: 440 wide at the right, a sheet from below on a phone. The page stays
 * usable, so a press on another row moves the panel there. J and K walk the list, Esc closes.
 */
export function SidePanel({
  over,
  title,
  face,
  state,
  beside,
  onClose,
  onStep,
  actions,
  children,
}: {
  /** What kind of thing this is, small over the title. */
  over?: string
  title: ReactNode
  face?: ReactNode
  /** The line under the title. */
  state?: ReactNode
  /** At the right of the title. */
  beside?: ReactNode
  onClose: () => void
  /** To the next row (1) or the one before (-1). */
  onStep?: ((by: 1 | -1) => void) | undefined
  actions?: ReactNode
  children?: ReactNode
}) {
  const { veil, box } = useLeaving()
  const backTo = useBackTo()
  useEffect(() => {
    if (onStep === undefined) return
    const key = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey) return
      if (
        e.target instanceof HTMLElement &&
        e.target.closest('input,textarea,select,[contenteditable]')
      )
        return
      if (e.key === 'j' || e.key === 'k') {
        e.preventDefault()
        onStep(e.key === 'j' ? 1 : -1)
      }
    }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [onStep])
  return (
    <Dialog.Root open modal={false} onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <button
          ref={veil}
          type="button"
          aria-hidden="true"
          tabIndex={-1}
          onClick={onClose}
          className={cn(
            'fade-in fixed inset-0 z-[70] hidden animate-in border-0 bg-veil duration-[180ms] max-rail:block',
            LEAVES,
          )}
        />
        <Dialog.Content
          ref={box}
          data-side-panel=""
          aria-describedby={undefined}
          // A press on another row moves the panel; it does not close it.
          onInteractOutside={(e) => e.preventDefault()}
          onOpenAutoFocus={(e) => e.preventDefault()}
          onCloseAutoFocus={backTo}
          className={cn(
            'fixed top-2.5 right-2.5 z-[71] flex max-h-[calc(100dvh-20px)] min-h-[min(420px,calc(100dvh-20px))] w-[440px] flex-col overflow-hidden rounded-[14px] bg-popover text-foreground shadow-float outline-none max-[62.5rem]:w-[400px]',
            'slide-in-from-right-4 fade-in animate-in duration-[180ms] ease-(--glide)',
            LEAVES,
            'data-[state=closed]:slide-out-to-right-4 max-rail:data-[state=closed]:slide-out-to-right-0 max-rail:data-[state=closed]:slide-out-to-bottom-6',
            'max-rail:slide-in-from-bottom-6 max-rail:slide-in-from-right-0 max-rail:inset-x-0 max-rail:top-auto max-rail:bottom-0 max-rail:max-h-[86dvh] max-rail:min-h-0 max-rail:w-auto max-rail:rounded-t-[18px] max-rail:rounded-b-none',
          )}
        >
          <div className="flex flex-none items-center gap-0.5 px-3 pt-3">
            <span className="mr-auto pl-3 text-muted-foreground text-ui">{over}</span>
            {onStep !== undefined && (
              <>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label="The one before"
                  title="The one before"
                  onClick={() => onStep(-1)}
                >
                  <ChevronUpIcon />
                </Button>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label="The next one"
                  title="The next one"
                  onClick={() => onStep(1)}
                >
                  <ChevronDownIcon />
                </Button>
              </>
            )}
            <Dialog.Close asChild>
              <Button variant="ghost" size="icon-sm" aria-label="Close">
                <XIcon />
              </Button>
            </Dialog.Close>
          </div>
          <div
            data-scroll=""
            className="[container:board_table/inline-size] flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto overscroll-contain px-6 pt-1 pb-6 max-rail:px-5 max-rail:pb-[calc(24px+env(safe-area-inset-bottom))]"
          >
            <header className="flex items-center gap-3.5">
              {face}
              <div className="min-w-0 flex-1">
                <Dialog.Title className="m-0 text-section [overflow-wrap:anywhere]">
                  {title}
                </Dialog.Title>
                {state !== undefined && (
                  <div className="mt-0.5 flex flex-wrap items-center gap-x-2 text-muted-foreground text-ui">
                    {state}
                  </div>
                )}
              </div>
              {beside}
            </header>
            {children}
          </div>
          {actions !== undefined && (
            <footer className="flex flex-none flex-wrap items-center gap-2 border-border border-t px-6 py-3.5 max-rail:px-5 max-rail:pb-[calc(14px+env(safe-area-inset-bottom))]">
              {actions}
            </footer>
          )}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}

/** A heading inside a panel. */
export const PANEL_TITLE = 'm-0 text-body font-bold text-foreground'
