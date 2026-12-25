import { useRouter } from '@tanstack/react-router'
import { SearchIcon, XIcon } from 'lucide-react'
import { Dialog } from 'radix-ui'
import { useEffect, useMemo, useRef, useState } from 'react'
import { client } from '../../lib/client'
import { cn } from '../../lib/cn'
import type { ModuleManifest } from '../../lib/modules/manifest'
import type { ThemeChoice } from '../../lib/theme'
import { fetchMachineNodesFn } from '../../server/machines'
import { saveTheme } from '../../server/settings'
import { fetchPaletteFn } from '../../server/shell'
import { AppIcon } from '../controls'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { type Found, find, inLogs, type SearchData, searchItems, type Verb } from './search-items'

// Search: one field over every place, app, device, log and action. The apps, devices and logs are
// asked when it opens; the pages are already here.

const RECENT = 'daedalus:recent'
const NOTHING: SearchData = { apps: [], nodes: [], logs: [] }

function recent(): string[] {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(RECENT) ?? '[]')
    return Array.isArray(v) ? v.filter((x) => typeof x === 'string') : []
  } catch {
    return []
  }
}
function remember(id: string) {
  try {
    localStorage.setItem(
      RECENT,
      JSON.stringify([id, ...recent().filter((x) => x !== id)].slice(0, 5)),
    )
  } catch {
    // Private mode: nothing is remembered.
  }
}

export function Search({
  open,
  onOpenChange,
  modules,
  theme,
  onFold,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  modules: readonly ModuleManifest[]
  theme: ThemeChoice
  onFold: () => void
}) {
  const [data, setData] = useState(NOTHING)
  useEffect(() => {
    if (!open) return
    let live = true
    const put = (part: Partial<SearchData>) => live && setData((d) => ({ ...d, ...part }))
    fetchPaletteFn().then(
      ({ apps, logs }) => put({ apps, logs }),
      () => undefined,
    )
    fetchMachineNodesFn().then(
      (nodes) => put({ nodes }),
      () => undefined,
    )
    return () => {
      live = false
    }
  }, [open])
  const items = useMemo(() => {
    // A phone has no bar to fold.
    const phone = window.matchMedia('(width < 45rem)').matches
    return searchItems(modules, data, client.signOut).filter(
      (i) => !phone || !('verb' in i.go) || i.go.verb !== 'fold',
    )
  }, [modules, data])
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="fade-in fixed inset-0 z-[90] animate-in bg-veil duration-[120ms] data-[state=closed]:animate-out data-[state=closed]:fade-out" />
        <Dialog.Content
          aria-describedby={undefined}
          data-place="frame/search"
          className="fade-in zoom-in-[0.98] data-[state=closed]:fade-out data-[state=closed]:animate-out animate-in duration-[120ms] ease-(--glide) fixed top-[13vh] left-1/2 z-[95] w-[min(580px,calc(100vw-2rem))] -translate-x-1/2 overflow-hidden rounded-2xl bg-popover shadow-float outline-none max-rail:top-[calc(12px+env(safe-area-inset-top))] max-rail:w-[calc(100vw-1.5rem)]"
        >
          <Dialog.Title className="sr-only">Search</Dialog.Title>
          <Field items={items} theme={theme} onFold={onFold} onDone={() => onOpenChange(false)} />
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  )
}

const SCHEME = { 'theme-light': 'light', 'theme-dark': 'dark', 'theme-system': 'system' } as const

/** Mounted while open, so every opening starts empty. */
function Field({
  items,
  theme,
  onFold,
  onDone,
}: {
  items: readonly Found[]
  theme: ThemeChoice
  onFold: () => void
  onDone: () => void
}) {
  const router = useRouter()
  const { run } = useAction()
  const [query, setQuery] = useState('')
  const [at, setAt] = useState(0)
  const [last] = useState(recent)
  const list = useRef<HTMLDivElement>(null)

  /** There is more of the list below. */
  const [below, setBelow] = useState(false)
  const measure = () => {
    const el = list.current
    if (el !== null) setBelow(el.scrollHeight - el.clientHeight - el.scrollTop > 4)
  }

  const groups = useMemo(() => {
    const q = query.trim()
    if (q === '')
      return [
        { name: 'Recent', items: last.flatMap((id) => items.find((i) => i.id === id) ?? []) },
        { name: 'Do', items: items.filter((i) => i.group === 'Do') },
      ].filter((g) => g.items.length > 0)
    // Grouped in the order of each group's best answer.
    const by = new Map<string, Found[]>()
    for (const i of [...find(items, q), inLogs(q)]) {
      const g = by.get(i.group)
      if (g === undefined) by.set(i.group, [i])
      else g.push(i)
    }
    return [...by].map(([name, found]) => ({ name, items: found }))
  }, [items, query, last])
  const flat = useMemo(() => groups.flatMap((g) => g.items), [groups])
  const on = Math.min(at, flat.length - 1)

  // biome-ignore lint/correctness/useExhaustiveDependencies: another list is another chosen row.
  useEffect(() => {
    list.current?.querySelector('[aria-selected=true]')?.scrollIntoView({ block: 'nearest' })
    measure()
  }, [on, flat])

  const verb = (v: Verb) => {
    if (v === 'fold') return onFold()
    run(() => saveTheme({ data: { presetId: theme.presetId, scheme: SCHEME[v] } }))
  }
  const choose = (item: Found) => {
    onDone()
    if (item.id !== 'logs?') remember(item.id)
    if ('to' in item.go) void router.navigate(item.go.to)
    else if ('href' in item.go) window.location.assign(item.go.href)
    else verb(item.go.verb)
  }
  const onKeyDown = (e: React.KeyboardEvent) => {
    const by =
      e.key === 'ArrowDown' || (e.ctrlKey && e.key === 'n')
        ? 1
        : e.key === 'ArrowUp' || (e.ctrlKey && e.key === 'p')
          ? -1
          : 0
    if (by !== 0) {
      e.preventDefault()
      setAt((on + by + flat.length) % flat.length)
    } else if (e.key === 'Enter' && !e.nativeEvent.isComposing) {
      e.preventDefault()
      const item = flat[on]
      if (item !== undefined) choose(item)
    }
  }

  let index = -1
  return (
    <>
      <div className="flex h-14 items-center gap-3 px-5">
        <SearchIcon className="size-[18px] flex-none text-muted-foreground" />
        <input
          // biome-ignore lint/a11y/noAutofocus: it exists to be typed into
          autoFocus
          value={query}
          onChange={(e) => {
            setQuery(e.target.value)
            setAt(0)
          }}
          onKeyDown={onKeyDown}
          placeholder="Search apps, computers, logs, actions"
          className="h-full min-w-0 flex-1 border-0 bg-transparent text-detail font-normal text-foreground outline-none placeholder:text-muted-foreground"
          aria-label="Search"
          autoComplete="off"
          spellCheck={false}
          role="combobox"
          aria-expanded
          aria-controls="found"
          aria-activedescendant={`found-${String(on)}`}
        />
        <Dialog.Close asChild>
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label="Close"
            className="-mr-2 hidden max-rail:inline-flex"
          >
            <XIcon />
          </Button>
        </Dialog.Close>
      </div>
      <div
        ref={list}
        onScroll={measure}
        id="found"
        role="listbox"
        aria-label="Found"
        className={cn(
          'max-h-[min(396px,60vh)] overflow-y-auto overscroll-contain border-border border-t p-1.5',
          below && '[mask-image:linear-gradient(black_calc(100%-40px),transparent)]',
        )}
      >
        {groups.map((g) => (
          <div key={g.name}>
            <div className="px-3.5 pt-2.5 pb-1 text-note text-muted-foreground">{g.name}</div>
            {g.items.map((item) => {
              index += 1
              const i = index
              return (
                // biome-ignore lint/a11y/useKeyWithClickEvents: the keys are the field's, which points here
                <div
                  key={item.id}
                  id={`found-${String(i)}`}
                  role="option"
                  aria-selected={i === on}
                  tabIndex={-1}
                  onMouseMove={() => setAt(i)}
                  onClick={() => choose(item)}
                  className={cn(
                    'flex h-10 cursor-pointer items-center gap-3 rounded-[9px] px-3.5 text-body font-medium text-foreground max-rail:h-11',
                    i === on && 'bg-raised dark:bg-lifted',
                  )}
                >
                  {'app' in item.icon ? (
                    <AppIcon name={item.icon.app} hasIcon size={18} />
                  ) : (
                    <item.icon className="size-[18px] flex-none text-muted-foreground" />
                  )}
                  <span className="min-w-0 truncate">
                    {item.label}
                    {item.sub !== undefined && (
                      <span className="text-muted-foreground"> › {item.sub}</span>
                    )}
                  </span>
                </div>
              )
            })}
          </div>
        ))}
      </div>
      <div className="flex gap-4 border-border border-t px-5 py-[9px] text-note text-muted-foreground max-rail:hidden">
        <span>↑↓ Move</span>
        <span>↵ Open</span>
        <span>Esc Close</span>
      </div>
    </>
  )
}
