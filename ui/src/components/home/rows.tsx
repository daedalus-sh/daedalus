import { Link, type NavigateOptions } from '@tanstack/react-router'
import { ChevronRight, type LucideIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import type { Owner } from '../../host/controller/generated'
import { cn } from '../../lib/cn'
import { markOf } from '../../lib/marks'
import { AppIcon } from '../controls'
import { IconTile } from '../icon-tile'

/** The picture of a service, or an icon for what has none. */
export function Face({
  owner,
  icon: Icon,
  size = 32,
}: {
  owner?: Owner | null
  icon: LucideIcon
  size?: number
}) {
  if (owner?.kind === 'app') return <AppIcon name={owner.id} hasIcon size={size} />
  const mark = owner?.kind === 'module' ? markOf(owner.id) : null
  if (mark !== null) return <IconTile src={mark} size={size} />
  return (
    <span
      className="grid flex-none place-items-center rounded-[23%] bg-raised text-foreground in-[.bg-raised]:bg-lifted"
      style={{ width: size, height: size }}
    >
      <Icon size={size * 0.56} strokeWidth={1.75} aria-hidden="true" />
    </span>
  )
}

const ROW =
  'relative isolate flex min-h-12 w-full cursor-pointer items-center gap-3.5 border-0 bg-transparent p-0 text-left text-body text-foreground no-underline outline-none before:absolute before:-inset-x-3 before:-inset-y-px before:-z-10 before:rounded-[10px] before:bg-raised before:opacity-0 hover:no-underline hover:before:opacity-100 focus-visible:before:opacity-100 focus-visible:before:ring-2 focus-visible:before:ring-ring max-rail:min-h-[58px] max-rail:py-2'

/** One row: what, what of it, a value, and where it leads. On a phone in two lines. */
export function Row({
  to,
  onClick,
  face,
  name,
  what,
  more,
  value,
  tight = false,
}: {
  /** Where it leads; `onClick` for a row that opens something here; neither is a plain row. */
  to?: NavigateOptions | null
  onClick?: () => void
  face: ReactNode
  name: string
  what: ReactNode
  /** The rest of it, under the row. */
  more?: ReactNode
  value?: ReactNode
  /** The names of its list are short: the rest gets the room. */
  tight?: boolean
}) {
  // With a second line everything stands on the first.
  const row = cn(ROW, more !== undefined && 'items-start py-2')
  const inner = (
    <>
      {face}
      <span className={cn('min-w-0 flex-1', more !== undefined && 'pt-[5px] max-rail:pt-0')}>
        <span className="flex min-w-0 items-baseline gap-3.5 max-rail:block">
          <b
            className={cn(
              'flex-none truncate font-semibold max-rail:block max-rail:w-auto',
              tight ? 'w-[72px]' : 'w-[136px] @min-[44rem]/board:w-[220px]',
            )}
          >
            {name}
          </b>
          <span className="min-w-0 flex-1 truncate text-muted-foreground max-rail:line-clamp-2 max-rail:whitespace-normal max-rail:text-pretty max-rail:text-ui">
            {what}
          </span>
        </span>
        {more !== undefined && (
          <span
            className={cn(
              'block text-muted-foreground text-ui [overflow-wrap:anywhere] max-rail:pl-0',
              tight ? 'pl-[86px]' : 'pl-[150px] @min-[44rem]/board:pl-[234px]',
            )}
          >
            {more}
          </span>
        )}
      </span>
      {value !== undefined && value !== null && (
        <span
          className={cn(
            'flex flex-none items-center gap-2 whitespace-nowrap text-muted-foreground tabular-nums max-rail:text-ui',
            more !== undefined && 'mt-[5px] max-rail:mt-0',
          )}
        >
          {value}
        </span>
      )}
    </>
  )
  const leads = (
    <ChevronRight
      aria-hidden="true"
      className={cn('-ml-1 size-4 flex-none text-faint', more !== undefined && 'mt-2')}
    />
  )
  return (
    <li className="border-border border-t first:border-t-0">
      {to != null ? (
        <Link {...to} activeProps={{}} data-row="" className={row}>
          {inner}
          {leads}
        </Link>
      ) : onClick !== undefined ? (
        <button type="button" data-row="" className={row} onClick={onClick}>
          {inner}
          {leads}
        </button>
      ) : (
        <div className={cn(row, 'cursor-default before:hidden')}>{inner}</div>
      )}
    </li>
  )
}

export function Rows({ children, label }: { children: ReactNode; label: string }) {
  return (
    <ul className="-my-1 m-0 list-none p-0" aria-label={label}>
      {children}
    </ul>
  )
}

/** A place for rows that were never read, or the word that they could not be. */
export function NoRows({ failed, n = 3 }: { failed: boolean; n?: number }) {
  if (failed)
    return <p className="m-0 py-3 text-muted-foreground text-ui">This could not be read now.</p>
  return (
    <div aria-hidden="true">
      {Array.from({ length: n }, (_, i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: they are all the same.
        <div key={i} className="flex min-h-12 items-center gap-3.5 max-rail:min-h-[58px]">
          <span className="size-8 rounded-[23%] bg-raised" />
          <span className="h-3 w-24 rounded bg-raised" />
          <span className="h-3 flex-1 rounded bg-raised" />
        </div>
      ))}
    </div>
  )
}

/** "Show all", at the right of a section's title: a large target on a phone. */
export function AllLink({ to, children }: { to: NavigateOptions; children: ReactNode }) {
  return (
    <Link
      {...to}
      className="relative font-medium text-muted-foreground no-underline before:absolute before:-inset-x-2 before:-inset-y-3 hover:text-foreground hover:no-underline"
    >
      {children}
    </Link>
  )
}
