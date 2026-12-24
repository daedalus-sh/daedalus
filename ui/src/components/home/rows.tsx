import { Link, type NavigateOptions } from '@tanstack/react-router'
import { ChevronRight, type LucideIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import type { Owner } from '../../host/controller/generated'
import { cn } from '../../lib/cn'
import { markOf } from '../../lib/marks'
import { AppIcon } from '../controls'
import { IconTile } from '../icon-tile'
import { Coming } from '../together'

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
  'relative isolate flex min-h-12 w-full cursor-pointer items-center gap-3.5 border-0 bg-transparent p-0 text-left text-body text-foreground no-underline outline-none before:absolute before:-inset-x-3 before:-inset-y-px before:-z-10 before:rounded-[10px] before:bg-raised before:opacity-0 before:transition-opacity before:duration-[120ms] active:before:bg-press hover:no-underline hover:before:opacity-100 focus-visible:before:opacity-100 focus-visible:before:ring-2 focus-visible:before:ring-ring max-rail:min-h-[58px] max-rail:py-2'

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
  const inner = (
    <>
      {face}
      <span
        className={cn(
          'flex min-w-0 flex-1 gap-3.5 max-rail:block',
          more === undefined ? 'items-baseline' : 'items-center py-2 max-rail:py-0',
        )}
      >
        <b
          className={cn(
            'max-w-[60%] flex-none truncate font-semibold max-rail:block max-rail:max-w-none max-rail:min-w-0 max-rail:whitespace-normal max-rail:[overflow-wrap:anywhere]',
            tight
              ? 'min-w-[88px]'
              : 'min-w-[136px] @min-[44rem]/board:w-[220px] @min-[44rem]/board:whitespace-normal',
          )}
        >
          {name}
        </b>
        <span className="min-w-0 flex-1 text-muted-foreground max-rail:text-ui">
          <span className="block truncate max-rail:line-clamp-2 max-rail:text-balance max-rail:whitespace-normal">
            {what}
          </span>
          {more !== undefined && (
            <span className="block text-ui [overflow-wrap:anywhere] [text-wrap:pretty]">
              {more}
            </span>
          )}
        </span>
      </span>
      {value !== undefined && value !== null && (
        <span className="flex flex-none items-center gap-2 whitespace-nowrap text-muted-foreground tabular-nums max-rail:text-ui">
          {value}
        </span>
      )}
    </>
  )
  const leads = <ChevronRight aria-hidden="true" className="-ml-1 size-4 flex-none text-faint" />
  return (
    <li className="border-border border-t first:border-t-0">
      {to != null ? (
        <Link {...to} activeProps={{}} data-row="" className={ROW}>
          {inner}
          {leads}
        </Link>
      ) : onClick !== undefined ? (
        <button type="button" data-row="" className={ROW} onClick={onClick}>
          {inner}
          {leads}
        </button>
      ) : (
        <div className={cn(ROW, 'cursor-default before:hidden')}>{inner}</div>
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
      <Coming />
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
