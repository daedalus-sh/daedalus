import { cn } from '../lib/cn'

/**
 * A service's mark on its tile: white in both themes, because a mark is drawn for white. `full` is an
 * icon that is already a tile of its own (an app's), and fills it.
 */
export function IconTile({
  src,
  size = 32,
  full = false,
  className,
}: {
  src: string
  size?: number
  full?: boolean
  className?: string
}) {
  return (
    <span
      className={cn(
        'relative block flex-none overflow-hidden rounded-[23%] bg-white after:absolute after:inset-0 after:rounded-[inherit] after:shadow-[inset_0_0_0_1px_var(--rim)] dark:brightness-90',
        className,
      )}
      style={{ width: size, height: size }}
    >
      <img
        src={src}
        alt=""
        decoding="async"
        className={cn(
          'absolute [color-scheme:light]',
          full ? 'inset-0 size-full object-cover' : 'inset-[16%] size-[68%] object-contain',
        )}
      />
    </span>
  )
}
