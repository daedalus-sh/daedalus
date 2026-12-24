// Choosing the repository. A combobox, not a column of buttons: a hundred repositories would be a
// hundred tab stops. The field keeps the focus and the arrows move the choice (`aria-activedescendant`).
// One that is an app already leads to that app.

import { Link, useRouter } from '@tanstack/react-router'
import { SearchIcon } from 'lucide-react'
import { type KeyboardEvent, useEffect, useId, useRef, useState } from 'react'
import type { Repo } from '../../lib/apps/replies'
import { appTo } from '../shell/open'
import { Input } from '../ui/input'
import { RepoCells } from './repo-row'

const ROW =
  'relative isolate flex min-h-14 w-full cursor-pointer items-center gap-3.5 border-0 bg-transparent p-0 py-2 text-left text-body text-foreground no-underline outline-none before:absolute before:-inset-x-3 before:inset-y-0 before:-z-10 before:rounded-[10px] before:bg-raised before:opacity-0 hover:no-underline group-aria-selected/opt:before:opacity-100 [@media(hover:none)]:before:hidden'

export function RepoPicker({
  repos,
  taken,
  search,
  onSearch,
  onPick,
}: {
  repos: readonly Repo[]
  taken: readonly string[]
  search: string
  onSearch: (v: string) => void
  onPick: (r: Repo) => void
}) {
  const router = useRouter()
  const base = useId()
  const listId = `${base}-list`
  const optionId = (i: number) => `${base}-opt-${String(i)}`
  const listRef = useRef<HTMLDivElement>(null)
  const [active, setActive] = useState(0)

  const asked = search.trim().toLowerCase()
  const visible = repos.filter((r) =>
    `${r.name} ${r.description ?? ''}`.toLowerCase().includes(asked),
  )
  const at = Math.min(active, Math.max(visible.length - 1, 0))
  const byKey = useRef(false)
  useEffect(() => {
    // Only the arrows move the page: a pointer is where it is.
    if (!byKey.current) return
    listRef.current
      ?.querySelector(`[data-index="${String(at)}"]`)
      ?.scrollIntoView({ block: 'nearest' })
  }, [at])

  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    const n = visible.length
    const to =
      e.key === 'ArrowDown'
        ? (at + 1) % n
        : e.key === 'ArrowUp'
          ? (at - 1 + n) % n
          : e.key === 'Home'
            ? 0
            : e.key === 'End'
              ? n - 1
              : null
    if (to !== null && n > 0) {
      e.preventDefault()
      byKey.current = true
      setActive(to)
    } else if (e.key === 'Enter') {
      e.preventDefault()
      const r = visible[at]
      if (r === undefined) return
      if (taken.includes(r.name)) void router.navigate(appTo(r.name))
      else onPick(r)
    } else if (e.key === 'Escape' && search !== '') {
      e.preventDefault()
      onSearch('')
    }
  }
  const point = (i: number) => {
    byKey.current = false
    setActive(i)
  }

  return (
    <div className="pb-24">
      <div className="mb-4 flex items-center gap-4">
        <span className="relative w-full max-w-sm">
          <SearchIcon
            aria-hidden="true"
            className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground"
          />
          <Input
            type="search"
            className="rounded-full bg-raised pl-9 shadow-none"
            placeholder="Find a repository"
            aria-label="Find a repository"
            value={search}
            role="combobox"
            aria-expanded={visible.length > 0}
            aria-controls={listId}
            aria-autocomplete="list"
            aria-activedescendant={visible.length === 0 ? undefined : optionId(at)}
            onKeyDown={onKeyDown}
            onChange={(e) => {
              onSearch(e.target.value)
              point(0)
            }}
          />
        </span>
        <span className="ml-auto flex-none text-muted-foreground text-ui tabular-nums">
          {asked === ''
            ? String(repos.length)
            : `${String(visible.length)} of ${String(repos.length)}`}
        </span>
      </div>
      <div id={listId} ref={listRef} role="listbox" aria-label="Repositories">
        {visible.map((r, i) => (
          <div
            key={r.name}
            id={optionId(i)}
            className="group/opt border-border border-t first:border-t-0"
            role="option"
            aria-selected={i === at}
            data-index={String(i)}
            tabIndex={-1}
            onMouseMove={() => point(i)}
          >
            {taken.includes(r.name) ? (
              <Link {...appTo(r.name)} activeProps={{}} className={ROW} tabIndex={-1}>
                <RepoCells repo={r} taken />
              </Link>
            ) : (
              <button type="button" className={ROW} tabIndex={-1} onClick={() => onPick(r)}>
                <RepoCells repo={r} taken={false} />
              </button>
            )}
          </div>
        ))}
        {visible.length === 0 && (
          <p className="m-0 py-6 text-muted-foreground">No repository called “{search.trim()}”.</p>
        )}
      </div>
    </div>
  )
}
