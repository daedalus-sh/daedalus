import { ChevronDownIcon, ChevronUpIcon, XIcon } from 'lucide-react'
import { Dialog } from 'radix-ui'
import { type ReactNode, useEffect } from 'react'
import { cn } from '../../lib/cn'
import { Button } from '../ui/button'

/** From here the page gives the panel its own column instead of lying under it. */
const BESIDE = '(min-width: 1240px)'

/** How many panels are open: the page gives room once. */
let open = 0
function useRoom() {
  useEffect(() => {
    const page = document.querySelector<HTMLElement>('main')
    const wide = window.matchMedia(BESIDE)
    const fit = () => page?.style.setProperty('padding-right', wide.matches ? '448px' : '')
    open++
    fit()
    wide.addEventListener('change', fit)
    return () => {
      wide.removeEventListener('change', fit)
      if (--open === 0) page?.style.removeProperty('padding-right')
    }
  }, [])
}

/**
 * One thing beside its list: 440 wide at the right, a sheet from below on a phone. The page stays
 * usable, so a press on another row moves the panel there. J and K walk the list, Esc closes.
 */
export function SidePanel({
  title,
  face,
  state,
  onClose,
  onStep,
  actions,
  children,
}: {
  title: string
  face?: ReactNode
  /** The line under the title. */
  state?: ReactNode
  onClose: () => void
  /** To the next row (1) or the one before (-1). */
  onStep?: (by: 1 | -1) => void
  actions?: ReactNode
  children?: ReactNode
}) {
  useRoom()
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
          type="button"
          aria-hidden="true"
          tabIndex={-1}
          onClick={onClose}
          className="fixed inset-0 z-[70] hidden border-0 bg-[color-mix(in_oklch,var(--overlay)_45%,transparent)] max-rail:block"
        />
        <Dialog.Content
          data-side-panel=""
          aria-describedby={undefined}
          // A press on another row moves the panel; it does not close it.
          onInteractOutside={(e) => e.preventDefault()}
          onOpenAutoFocus={(e) => e.preventDefault()}
          className={cn(
            'fixed top-2.5 right-2.5 z-[71] flex max-h-[calc(100dvh-20px)] w-[440px] max-[62.5rem]:w-[400px] flex-col overflow-hidden rounded-[14px] bg-popover text-foreground shadow-float outline-none',
            'data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:slide-in-from-right-4 motion-reduce:animate-none',
            'max-rail:top-auto max-rail:right-0 max-rail:bottom-0 max-rail:left-0 max-rail:max-h-[86dvh] max-rail:w-auto max-rail:rounded-b-none',
          )}
        >
          <div className="flex flex-none items-center gap-1 px-3 pt-3">
            <span className="flex-1" />
            {onStep !== undefined && (
              <>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label="The one before"
                  onClick={() => onStep(-1)}
                >
                  <ChevronUpIcon />
                </Button>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label="The next one"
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
          <div className="@container/board flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto overscroll-contain px-6 pt-1 pb-6 max-rail:px-5 max-rail:pb-[calc(24px+env(safe-area-inset-bottom))]">
            <header className="flex items-center gap-3.5">
              {face}
              <div className="min-w-0">
                <Dialog.Title className="m-0 text-section [overflow-wrap:anywhere]">
                  {title}
                </Dialog.Title>
                {state !== undefined && (
                  <div className="mt-0.5 flex flex-wrap items-center gap-x-2 text-muted-foreground text-ui">
                    {state}
                  </div>
                )}
              </div>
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
