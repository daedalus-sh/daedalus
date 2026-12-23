import { cva, type VariantProps } from 'class-variance-authority'
import { Slot } from 'radix-ui'
import type { ComponentProps } from 'react'
import { useWaits } from '../../lib/client/waits'
import { cn } from '../../lib/cn'

/**
 * Every button of the app. `default` is the one main action of a page, a
 * panel or a problem; everything beside it is `outline` (the plain fill).
 * `ghost` has no fill at rest, `destructive` is red words on the plain fill,
 * grey until it can be pressed.
 *
 * `sm` is for a row, `lg` for a page whose whole point is the button. An
 * icon alone (`icon`, `icon-sm`) is round and always has an `aria-label`.
 * On a phone the area that answers a finger is 44 high, whatever the size.
 */
const PLAIN =
  'bg-raised text-foreground in-[.bg-raised]:bg-lifted in-[.bg-raised]:hover:not-disabled:bg-press hover:not-disabled:bg-lifted active:not-disabled:bg-press aria-pressed:bg-lifted aria-expanded:bg-lifted'

const buttonVariants = cva(
  "relative inline-flex shrink-0 cursor-pointer select-none items-center justify-center gap-[7px] whitespace-nowrap rounded-full border-0 text-ui font-semibold no-underline transition-[background-color,opacity,scale] duration-[120ms] active:not-disabled:scale-[0.97] hover:no-underline disabled:cursor-not-allowed disabled:text-faint [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4 max-rail:after:absolute max-rail:after:inset-x-0 max-rail:after:inset-y-[calc((100%-44px)/2)] max-rail:after:content-['']",
  {
    variants: {
      variant: {
        default:
          'bg-primary text-primary-foreground disabled:bg-raised hover:not-disabled:opacity-86 active:not-disabled:opacity-75',
        outline: PLAIN,
        ghost:
          'bg-transparent text-muted-foreground hover:not-disabled:bg-raised hover:not-disabled:text-foreground active:not-disabled:bg-press aria-expanded:bg-raised aria-expanded:text-foreground',
        destructive: cn(PLAIN, 'text-danger-ink'),
        link: 'active:not-disabled:scale-100 rounded-sm font-medium text-foreground underline decoration-faint underline-offset-[3px] hover:underline hover:decoration-current',
      },
      size: {
        sm: 'h-7 px-3 text-note max-rail:h-8.5 max-rail:text-ui',
        default: 'h-9 px-4 max-rail:h-10',
        lg: 'h-11 px-6',
        icon: 'size-9 max-rail:size-10',
        'icon-sm': 'size-7 max-rail:size-9',
      },
    },
    compoundVariants: [{ variant: 'link', className: 'h-auto p-0 max-rail:h-auto' }],
    defaultVariants: {
      variant: 'default',
      size: 'default',
    },
  },
)

function Button({
  className,
  variant,
  size,
  asChild = false,
  ...props
}: ComponentProps<'button'> & VariantProps<typeof buttonVariants> & { asChild?: boolean }) {
  const Comp = asChild ? Slot.Root : 'button'
  const waits = useWaits(props.disabled)
  return (
    <Comp
      data-slot="button"
      className={cn(buttonVariants({ variant, size, className }))}
      {...props}
      {...waits}
    />
  )
}

export { Button, buttonVariants }
