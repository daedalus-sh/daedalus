import type { ComponentProps } from 'react'
import { cn } from '../../lib/cn'
import { FIELD } from './input'

function Textarea({ className, ...props }: ComponentProps<'textarea'>) {
  return (
    <textarea
      data-slot="textarea"
      className={cn(FIELD, 'field-sizing-content block min-h-16 px-3 py-2', className)}
      {...props}
    />
  )
}

export { Textarea }
