import { cva, type VariantProps } from 'class-variance-authority'
import type { ComponentProps } from 'react'
import { cn } from '../../lib/cn'

/**
 * A sentence the page has to say: on the plain fill, with a dot when it is a
 * verdict. The body goes in `AlertDescription`; bare text falls in the
 * mark's column.
 */
const alertVariants = cva(
  "relative grid w-full grid-cols-[auto_1fr] items-start gap-x-2.5 gap-y-0.5 rounded-2xl bg-raised px-4.5 py-3.5 text-ui text-foreground [&>svg]:mt-0.5 [&>svg]:size-4 not-has-[>svg]:before:mt-1.5 not-has-[>svg]:before:size-2 not-has-[>svg]:before:rounded-full not-has-[>svg]:before:content-['']",
  {
    variants: {
      variant: {
        default:
          'grid-cols-[0_1fr] gap-x-0 before:hidden has-[>svg]:grid-cols-[auto_1fr] has-[>svg]:gap-x-2.5',
        destructive: 'before:bg-danger [&>svg]:text-danger',
        warning: 'before:bg-warning [&>svg]:text-warning',
        success: 'before:bg-success [&>svg]:text-success',
      },
    },
    defaultVariants: {
      variant: 'default',
    },
  },
)

function Alert({
  className,
  variant,
  ...props
}: ComponentProps<'div'> & VariantProps<typeof alertVariants>) {
  return (
    <div
      data-slot="alert"
      role="alert"
      className={cn(alertVariants({ variant }), className)}
      {...props}
    />
  )
}

function AlertTitle({ className, ...props }: ComponentProps<'div'>) {
  return (
    <div
      data-slot="alert-title"
      className={cn('col-start-2 text-body font-bold', className)}
      {...props}
    />
  )
}

function AlertDescription({ className, ...props }: ComponentProps<'div'>) {
  return (
    <div
      data-slot="alert-description"
      className={cn(
        'col-start-2 grid min-w-0 justify-items-start gap-1 text-muted-foreground [overflow-wrap:anywhere]',
        className,
      )}
      {...props}
    />
  )
}

export { Alert, AlertDescription, AlertTitle }
