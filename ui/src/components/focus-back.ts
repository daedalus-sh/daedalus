import { useCallback, useEffect, useRef } from 'react'
import { keepPlace } from '../lib/keep-place'

// A button that waits cannot hold the focus, and one that confirmed is gone with its question. Once
// the work is over, what was pressed has the focus again; where it is gone, the first button that
// stands in its place. Nothing is taken from a person who went on to something else.

/** What was chosen in a menu or a list was pressed on the button that opened it. */
function openerOf(at: Element): Element {
  const list = at.closest('[role=menu], [role=listbox]')
  if (list === null || list.id === '') return at
  return document.querySelector(`[aria-controls="${CSS.escape(list.id)}"]`) ?? at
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
  const back = useRef<(() => void) | null>(null)
  useEffect(() => {
    if (busy) return
    back.current?.()
    back.current = null
  }, [busy])
  // The button may go with the answer, and this with it.
  useEffect(() => () => back.current?.(), [])
  return useCallback(() => {
    const at = left ?? document.activeElement
    back.current = keepPlace(at === null ? null : openerOf(at))
  }, [])
}
