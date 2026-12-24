import { Link } from '@tanstack/react-router'
import { ChevronRight } from 'lucide-react'
import type { Row } from './open'

/** What is inside the open thing, listed on its first page on a phone, which has no bar to hold it. */
export function ItemRows({ rows }: { rows: readonly Row[] }) {
  return (
    <nav
      aria-label="Inside"
      data-place="frame/bar#Inside a thing"
      className="mb-11 hidden flex-col not-first:mt-8 max-rail:flex"
    >
      {rows
        .filter((r) => !r.on)
        .map(({ id, label, icon: Icon, to }) => (
          <Link
            key={id}
            {...to}
            className="flex min-h-[52px] items-center gap-3.5 border-border border-t text-body font-semibold text-foreground no-underline transition-colors duration-[120ms] first:border-t-0 hover:no-underline active:text-muted-foreground"
          >
            <Icon className="size-5 flex-none text-muted-foreground" strokeWidth={1.75} />
            <span className="min-w-0 flex-1 truncate">{label}</span>
            <ChevronRight className="size-4 flex-none text-faint" />
          </Link>
        ))}
    </nav>
  )
}
