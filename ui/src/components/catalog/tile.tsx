import { BoxIcon } from 'lucide-react'
import type { Says } from '../../lib/app-groups'
import { markOf } from '../../lib/marks'
import type { Shelf } from '../../lib/modules/catalog'
import { State } from '../apps/tiles'
import { Face } from '../home/rows'
import { IconTile } from '../icon-tile'
import { nameOf } from './words'

/** Its own mark, or a box. */
export function EntryFace({ s, size }: { s: Shelf; size: number }) {
  const mark = markOf(s.id, s.entry.icon === null ? undefined : `/${s.entry.icon}`)
  if (mark === null) return <Face icon={BoxIcon} size={size} />
  return <IconTile src={mark} size={size} />
}

/** One thing to add, or that is here: its icon, its name, and what to know of it. */
export function EntryTile({
  s,
  line,
  says,
  onOpen,
}: {
  s: Shelf
  line: string
  says: Says | null
  onOpen: () => void
}) {
  return (
    <li className="min-w-0">
      <button
        type="button"
        data-entry={s.id}
        className="flex h-[60px] w-full min-w-0 cursor-pointer items-center gap-3 rounded-xl border-0 bg-raised p-2.5 pr-3.5 text-left text-body text-foreground hover:bg-lifted"
        onClick={onOpen}
      >
        <EntryFace s={s} size={40} />
        <span className="min-w-0 flex-1">
          <b className="block truncate font-semibold leading-5">{nameOf(s)}</b>
          {says !== null ? (
            <State says={says} />
          ) : (
            line !== '' && (
              <span className="block truncate text-muted-foreground text-ui">{line}</span>
            )
          )}
        </span>
      </button>
    </li>
  )
}
