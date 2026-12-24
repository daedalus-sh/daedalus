import { SettingsIcon, XIcon } from 'lucide-react'
import { Dialog } from 'radix-ui'
import { type ReactNode, useCallback, useEffect, useId, useState } from 'react'
import { called } from '../lib/called'
import { cn } from '../lib/cn'
import type { ModuleSwitch } from '../lib/module-switch'
import { errorText } from '../lib/redact'
import { fetchModuleSwitchFn } from '../server/modules'
import { ServiceForm } from './service/settings'
import { DIALOG_OVERLAY, DIALOG_PANEL, FOOT, NOTE } from './tokens'
import { Button } from './ui/button'

// The cog on a service: one dialog that holds everything the operator may
// move about the stack a page fronts — on or off, where each of its
// hostnames answers, and whether the tunnel carries them.
//
// Every control here is a site edit (modules.enabled and modules.web in
// site.json) and lands on the next Apply, so each does two things and never a
// third: it writes the draft, and it says what the draft would do. Nothing
// here rebuilds. The Apply bar (pending-apply-bar.tsx, on every page) is where
// the change lands, as for every other site change. The same dialog opens
// from a module page's tab row, the module boards, the catalog and
// Server › System › Who does what.

/** The cog. Draws nothing for a tab that fronts no stack. */
export function ServiceSettingsButton({
  ids,
  size = 'sm',
  label,
}: {
  ids: readonly string[]
  size?: 'sm' | 'xs'
  /** Draw a labelled outline button instead of the bare cog — for an empty
      state, where the switch is the one thing to do. */
  label?: string
}) {
  const [open, setOpen] = useState(false)
  if (ids.length === 0) return null
  return (
    <ServiceSettingsDialog ids={ids} open={open} onOpenChange={setOpen}>
      <Dialog.Trigger asChild>
        {label !== undefined ? (
          <Button type="button" variant="outline" size="sm">
            <SettingsIcon />
            {label}
          </Button>
        ) : (
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label={`Settings of ${ids.map(called).join(', ')}`}
            title={`Settings of ${ids.map(called).join(', ')}`}
          >
            <SettingsIcon className={size === 'xs' ? 'size-[0.95rem]' : 'size-[1.05rem]'} />
          </Button>
        )}
      </Dialog.Trigger>
    </ServiceSettingsDialog>
  )
}

/**
 * The dialog itself, fetched when it opens: the switches are a footer's
 * worth of data, and a page must not wait on them.
 */
function ServiceSettingsDialog({
  ids,
  open,
  onOpenChange,
  children,
}: {
  ids: readonly string[]
  open: boolean
  onOpenChange: (open: boolean) => void
  /** The trigger, when the dialog is opened by one. */
  children?: ReactNode
}) {
  const key = ids.join(',')
  const [rows, setRows] = useState<ModuleSwitch[] | null>(null)
  const [failed, setFailed] = useState<string | null>(null)
  const [tick, setTick] = useState(0)
  const moved = useCallback(() => setTick((t) => t + 1), [])
  // biome-ignore lint/correctness/useExhaustiveDependencies: `tick` is the refetch trigger, on purpose
  useEffect(() => {
    if (!open || key === '') return
    let live = true
    fetchModuleSwitchFn({ data: { ids: key.split(',') } }).then(
      (r) => {
        if (!live) return
        setRows(r)
        setFailed(null)
      },
      (e: unknown) => {
        if (live) setFailed(errorText(e))
      },
    )
    return () => {
      live = false
    }
  }, [open, key, tick])
  const titleId = useId()

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      {children}
      <Dialog.Portal>
        <Dialog.Overlay className={DIALOG_OVERLAY} />
        <Dialog.Content className={DIALOG_PANEL} aria-labelledby={titleId}>
          <div className="mb-4 flex items-start gap-3">
            <div className="min-w-0 flex-auto">
              <Dialog.Title id={titleId} className="m-0 text-state font-semibold">
                {ids.map(called).join(', ')}
              </Dialog.Title>
              <Dialog.Description className={cn(NOTE, 'm-0 mt-0.5')}>
                On or off, where it answers, and who can reach it. Each change waits for Apply.
              </Dialog.Description>
            </div>
            <Dialog.Close asChild>
              <Button type="button" variant="ghost" size="icon-sm" aria-label="Close">
                <XIcon className="size-4" />
              </Button>
            </Dialog.Close>
          </div>
          {failed !== null ? (
            <div className="flex flex-wrap items-center gap-3">
              <p role="alert" className="m-0 text-danger-ink text-ui">
                {failed}
              </p>
              <Button type="button" variant="outline" size="sm" onClick={moved}>
                Try again
              </Button>
            </div>
          ) : rows === null ? (
            <p className={NOTE}>Reading…</p>
          ) : rows.length === 0 ? (
            <p className={NOTE}>There is nothing to set here.</p>
          ) : (
            <div className="flex flex-col gap-8">
              {rows.map((m) => (
                <section key={m.id}>
                  {rows.length > 1 && <h2 className="m-0 mb-2 text-section">{called(m.id)}</h2>}
                  <ServiceForm
                    m={m}
                    name={called(m.id)}
                    web={m.web}
                    alone={m.containers.length < 2}
                    onMoved={moved}
                  />
                </section>
              ))}
            </div>
          )}
          <p className={cn(FOOT, 'mt-4')}>
            Nothing changes yet. Apply, in the bar at the bottom of the page, does it.
          </p>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
