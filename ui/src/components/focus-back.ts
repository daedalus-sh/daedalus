import { useCallback, useEffect, useRef } from 'react'

// A button that waits cannot hold the focus, and one that confirmed is gone with its question. Once
// the work is over, what was pressed has the focus again; where it is gone, the first button that
// stands in its place. Nothing is taken from a person who went on to something else.

/** How far up from what was pressed its place is looked for. */
const NEAR = 4

function placeOf(pressed: Element): Element[] {
  const up: Element[] = []
  for (let e: Element | null = pressed; e !== null && up.length <= NEAR; e = e.parentElement)
    up.push(e)
  return up
}

/** Call what it gives as the work starts; `busy` false again ends it. */
export function useFocusBack(busy: boolean): () => void {
  const from = useRef<Element[]>([])
  useEffect(() => {
    if (busy || from.current.length === 0) return
    const [pressed, ...around] = from.current
    from.current = []
    if (document.activeElement !== document.body) return
    const to = pressed?.isConnected
      ? pressed
      : around.find((e) => e.isConnected)?.querySelector('button:not(:disabled)')
    if (to instanceof HTMLElement) to.focus({ preventScroll: true })
  }, [busy])
  return useCallback(() => {
    const at = document.activeElement
    from.current = at === null || at === document.body ? [] : placeOf(at)
  }, [])
}
