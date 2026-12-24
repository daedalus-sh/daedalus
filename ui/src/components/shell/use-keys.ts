import { useRouter } from '@tanstack/react-router'
import { useEffect, useRef } from 'react'
import type { ModuleManifest } from '../../lib/modules/manifest'
import { PLACES } from '../../lib/places'
import { type Open, rootOf } from './open'

const TYPING = 'input, textarea, select, [contenteditable=true]'
/** Something open over the page owns the keys. */
const OVER = '[role=dialog], [role=menu], [role=listbox]'
const ROWS = 'main [data-row], main tbody a, main li > a, main nav a:not([data-tab])'

/**
 * The keys of the frame: ⌘K Search, G then a place's letter, 1 to 9 the items beside the page, `[`
 * folds the bar, `/` finds on the page or searches, J and K walk the rows, Esc closes what is open on
 * the page, then goes one level up.
 */
export function useKeys({
  open,
  modules,
  alone,
  peek,
  fold,
  unpeek,
  search,
}: {
  open: Open
  modules: readonly ModuleManifest[]
  /** No Search and no places: nothing of the server's can be opened. */
  alone: boolean
  peek: boolean
  fold: () => void
  unpeek: () => void
  search: (open: (was: boolean) => boolean) => void
}) {
  const router = useRouter()
  const now = useRef({ open, modules, alone, peek, fold, unpeek, search })
  now.current = { open, modules, alone, peek, fold, unpeek, search }
  useEffect(() => {
    let g = 0
    const onKey = (e: KeyboardEvent) => {
      const s = now.current
      const key = e.key.toLowerCase()
      if ((e.metaKey || e.ctrlKey) && key === 'k') {
        e.preventDefault()
        if (!s.alone) s.search((o) => !o)
        return
      }
      if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey) return
      if (document.querySelector(OVER) !== null) return
      const at = e.target instanceof Element ? e.target : document.body
      if (at.matches(TYPING)) {
        if (key === 'escape' && at instanceof HTMLElement) at.blur()
        return
      }
      if (key === 'escape') {
        // A fold that was just opened closes first.
        const fold = at.closest<HTMLDetailsElement>('main details[open]')
        if (fold !== null) {
          fold.open = false
          return
        }
        const up = s.open.up.at(-1)
        if (s.peek) s.unpeek()
        else if (closeOne()) e.preventDefault()
        else if (up !== undefined) void router.navigate(up.to)
        return
      }
      if (key === '[') return s.fold()
      if (key === '/') {
        e.preventDefault()
        const find = document.querySelector<HTMLElement>('main input[type=search]')
        if (find !== null) find.focus()
        else if (!s.alone) s.search(() => true)
        return
      }
      if (Date.now() - g < 900) {
        g = 0
        const place = PLACES.find((p) => p.id.startsWith(key))
        if (place !== undefined) return void router.navigate(rootOf(place, s.modules).to)
      }
      if (key === 'g' && !s.alone) {
        g = Date.now()
        return
      }
      if (/^[1-9]$/.test(key)) {
        const row = s.open.thing?.rows[Number(key) - 1]
        if (row !== undefined) void router.navigate(row.to)
        return
      }
      if (key === 'j' || key === 'k') step(key === 'j' ? 1 : -1)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [router])
}

/** Closes what is open in the page: what has the focus, else the last. False when nothing is. */
function closeOne(): boolean {
  const open = [
    ...document.querySelectorAll<HTMLElement>(
      'main button[aria-expanded=true]:not([role=combobox]), main details[open] > summary',
    ),
  ].filter((e) => e.offsetParent !== null)
  const it = open.find((e) => e === document.activeElement) ?? open.at(-1)
  it?.click()
  return it !== undefined
}

function step(by: 1 | -1) {
  const rows = [...document.querySelectorAll<HTMLElement>(ROWS)].filter(
    (r) => r.offsetParent !== null,
  )
  const at = rows.indexOf(document.activeElement as HTMLElement)
  rows[Math.max(0, Math.min(rows.length - 1, at + by))]?.focus()
}
