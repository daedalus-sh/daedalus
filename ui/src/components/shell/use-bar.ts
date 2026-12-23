import { useCallback, useEffect, useState } from 'react'

const NARROW = '(width < 62.5rem)'
const root = () => document.documentElement

/**
 * The bar folded to its icons, and held open over the page.
 *
 * `<html data-nav>` says it was folded by hand: main.tsx sets it before React, the stylesheet reads
 * it, and the choice is kept per browser. A window under 1000 px folds it anyway; there the same
 * button lays it over the page (`data-bar-open`) until the next click.
 */
export function useBar(path: string) {
  const [peek, setPeek] = useState(false)
  useEffect(() => {
    root().toggleAttribute('data-bar-open', peek)
  }, [peek])
  // biome-ignore lint/correctness/useExhaustiveDependencies: a navigation closes it, whichever it was.
  useEffect(() => setPeek(false), [path])
  useEffect(() => {
    const narrow = window.matchMedia(NARROW)
    const close = () => setPeek(false)
    narrow.addEventListener('change', close)
    return () => narrow.removeEventListener('change', close)
  }, [])

  const toggle = useCallback(() => {
    if (window.matchMedia(NARROW).matches) return setPeek((p) => !p)
    const nav = root().dataset.nav === 'collapsed' ? 'open' : 'collapsed'
    root().dataset.nav = nav
    try {
      localStorage.setItem('daedalus:nav', nav)
    } catch {
      // Private mode: it folds, and is not remembered.
    }
  }, [])
  const close = useCallback(() => setPeek(false), [])
  return { peek, toggle, close }
}
