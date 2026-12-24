import { useCallback, useEffect, useRef } from 'react'

// A button that waits cannot hold the focus, and one that confirmed is gone with its question. Once
// the work is over, what was pressed has the focus again; where it is gone, the first button that
// stands in its place. Nothing is taken from a person who went on to something else.

/** How far up from what was pressed its place is looked for. */
const NEAR = 4

/** What was chosen in a menu or a list was pressed on the button that opened it. */
function openerOf(at: Element): Element {
  const list = at.closest('[role=menu], [role=listbox]')
  if (list === null || list.id === '') return at
  return document.querySelector(`[aria-controls="${CSS.escape(list.id)}"]`) ?? at
}

function placeOf(pressed: Element): Element[] {
  const up: Element[] = []
  for (let e: Element | null = pressed; e !== null && up.length <= NEAR; e = e.parentElement)
    up.push(e)
  return up
}

/** The field Enter is leaving, while what saves it runs. */
let left: Element | null = null

/** Enter in a field saved on leaving it: it is left, and has the focus again once it is saved. */
export function leaveField(field: HTMLElement) {
  left = field
  field.blur()
  left = null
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
    const at = left ?? document.activeElement
    from.current = at === null || at === document.body ? [] : placeOf(openerOf(at))
  }, [])
}
