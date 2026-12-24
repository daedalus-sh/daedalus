import { Link, type NavigateOptions } from '@tanstack/react-router'
import { CheckIcon, ChevronRight, type LucideIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import { cn } from '../../lib/cn'
import { IconTile } from '../icon-tile'
import { Dot } from '../viz'

/** One row of the list at the left of the reader. */
export function UpdateRow({
  name,
  says,
  icon,
  Fallback,
  on,
  careful = false,
  full = false,
  ticked,
  tickable = true,
  onTick,
  onOpen,
  refused = null,
  to,
}: {
  name: string
  says: ReactNode
  icon: string | null
  Fallback: LucideIcon
  on?: boolean
  careful?: boolean
  /** The icon is a whole tile already. */
  full?: boolean
  ticked?: boolean
  tickable?: boolean
  onTick?: () => void
  onOpen?: () => void
  /** Why the tick did not stay. */
  refused?: string | null
  /** It is updated on a page of its own. */
  to?: NavigateOptions
}) {
  const inner = (
    <>
      {icon === null ? (
        <span className="grid size-8 flex-none place-items-center rounded-[23%] bg-raised text-foreground in-aria-[current]:bg-lifted">
          <Fallback className="size-[18px]" strokeWidth={1.75} aria-hidden="true" />
        </span>
      ) : (
        <IconTile src={icon} size={32} full={full} />
      )}
      <span className="min-w-0 flex-1">
        <b className="block truncate font-semibold text-foreground text-ui leading-[17px]">
          {name}
        </b>
        <small className="block truncate text-muted-foreground text-note tabular-nums leading-[17px]">
          {says}
        </small>
      </span>
      {careful && (
        <Dot state="warn" label="Read before you update" title="Read before you update" />
      )}
    </>
  )
  const box = cn(
    'flex min-h-[50px] min-w-0 flex-1 cursor-pointer items-center gap-[11px] rounded-[10px] border-0 bg-transparent px-2.5 py-1.5 text-left no-underline outline-none hover:bg-raised hover:no-underline focus-visible:ring-2 focus-visible:ring-ring aria-[current]:bg-lifted @max-[52rem]/page:aria-[current]:bg-transparent',
  )
  return (
    <li className="flex flex-wrap items-center gap-2">
      {onTick === undefined ? (
        <span className="w-[18px] flex-none" />
      ) : (
        <button
          type="button"
          aria-pressed={ticked === true}
          aria-label={`Choose ${name}`}
          disabled={!tickable}
          onClick={onTick}
          className={cn(
            'relative grid size-[18px] flex-none cursor-pointer place-items-center rounded-[5px] border-0 bg-transparent p-0 text-primary-foreground shadow-[inset_0_0_0_1.5px_var(--faint)] outline-none after:absolute after:-inset-3 focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-default disabled:opacity-40',
            ticked === true && 'bg-primary shadow-none',
          )}
        >
          {ticked === true && <CheckIcon className="size-3" strokeWidth={3} aria-hidden="true" />}
        </button>
      )}
      {to === undefined ? (
        <button
          type="button"
          aria-current={on === true ? 'true' : undefined}
          onClick={onOpen}
          className={box}
        >
          {inner}
        </button>
      ) : (
        <Link {...to} activeProps={{}} className={box}>
          {inner}
          <ChevronRight aria-hidden="true" className="size-4 flex-none text-faint" />
        </Link>
      )}
      {refused !== null && (
        <p role="alert" className="m-0 w-full pb-2 pl-9 text-danger-ink text-note">
          {refused}
        </p>
      )}
    </li>
  )
}

export function UpdateGroup({ title, children }: { title?: string; children: ReactNode }) {
  return (
    <section>
      {title !== undefined && (
        <h2 className="m-0 mb-1 pl-9 font-normal text-muted-foreground text-note">{title}</h2>
      )}
      <ul className="m-0 flex list-none flex-col gap-px p-0">{children}</ul>
    </section>
  )
}
