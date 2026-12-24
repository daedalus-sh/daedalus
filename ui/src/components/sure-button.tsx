import { type ReactNode, useRef } from 'react'
import { cn } from '../lib/cn'
import { ARM_MS } from './armed-confirm'
import { Button, type buttonVariants } from './ui/button'
import { startHere, useArmed, useOpener } from './use-armed'

type Look = NonNullable<Parameters<typeof buttonVariants>[0]>

/** A second press this soon is the end of a double click, not an answer. */
const DOUBLE_MS = 350

/**
 * A button that asks before it does it, in its own place: the verb once more, and Cancel. Escape,
 * Cancel and ten seconds take the question away, and the keyboard is back on the button.
 */
export function SureButton({
  label,
  working,
  ask,
  busy = false,
  disabled = false,
  onSure,
  variant = 'ghost',
  size = 'sm',
  className,
  title,
  children,
}: {
  /** The verb, on both presses. */
  label: string
  /** The verb while it is done: "Removing…". */
  working: string
  /** What it costs, where the row does not say it. */
  ask?: ReactNode
  busy?: boolean
  disabled?: boolean
  onSure: () => void
  variant?: Look['variant']
  size?: Look['size']
  className?: string
  title?: string
  /** The buttons beside it, which make room for the question. */
  children?: ReactNode
}) {
  const [armed, arm, disarm] = useArmed(ARM_MS)
  const opener = useOpener(armed, !busy && !disabled)
  const at = useRef(0)
  if (armed)
    return (
      <>
        {ask !== undefined && <span className="text-subdued">{ask}</span>}
        <Button
          type="button"
          variant="destructive"
          size={size}
          className={className}
          onClick={() => {
            if (Date.now() - at.current < DOUBLE_MS) return
            disarm()
            onSure()
          }}
        >
          {label}
        </Button>
        <Button
          ref={startHere}
          type="button"
          variant="ghost"
          size={size}
          className={className}
          onClick={disarm}
        >
          Cancel
        </Button>
      </>
    )
  return (
    <>
      {children}
      <Button
        ref={opener}
        type="button"
        variant={variant}
        size={size}
        className={cn(className)}
        title={title}
        disabled={busy || disabled}
        onClick={() => {
          at.current = Date.now()
          arm()
        }}
      >
        {busy ? working : label}
      </Button>
    </>
  )
}
