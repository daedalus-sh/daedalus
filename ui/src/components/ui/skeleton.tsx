import type { ComponentProps } from 'react'
import { cn } from '../../lib/cn'

function Skeleton({ className, ...props }: ComponentProps<'div'>) {
  return <div data-slot="skeleton" className={cn('rounded-md bg-raised', className)} {...props} />
}

export { Skeleton }
