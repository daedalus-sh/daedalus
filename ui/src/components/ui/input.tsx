import type { ComponentProps } from 'react'
import { cn } from '../../lib/cn'

/** A field's edge, ground and focus; the textarea wears the same. 16px on a
    phone: iOS zooms the page into a field with smaller text. */
export const FIELD = cn(
  'w-full min-w-0 rounded-lg border-0 bg-card text-ui text-foreground shadow-[inset_0_0_0_1px_var(--input)] outline-none max-rail:text-state',
  'placeholder:text-muted-foreground',
  'focus-visible:shadow-[inset_0_0_0_2px_var(--ring)] focus-visible:outline-none',
  'aria-invalid:shadow-[inset_0_0_0_1px_var(--danger)]',
  'disabled:cursor-not-allowed disabled:opacity-50',
)

function Input({ className, type, ...props }: ComponentProps<'input'>) {
  return (
    <input
      type={type}
      data-slot="input"
      className={cn(
        FIELD,
        'h-9 px-3 max-rail:h-11',
        'file:mr-3 file:h-7 file:border-0 file:bg-transparent file:text-ui file:font-medium file:text-foreground',
        className,
      )}
      {...props}
    />
  )
}

export { Input }
