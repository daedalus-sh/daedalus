import { useCallback, useEffect, useRef, useState } from 'react'

const FADES = {
  '': '',
  after: '[mask-image:linear-gradient(to_right,black_calc(100%-2.5rem),transparent)]',
  before: '[mask-image:linear-gradient(to_left,black_calc(100%-2.5rem),transparent)]',
  both: '[mask-image:linear-gradient(to_right,transparent,black_2.5rem,black_calc(100%-2.5rem),transparent)]',
}

/**
 * A row wider than its place scrolls: the edge that has more fades, and the chosen one (`data-tab`)
 * is brought to the middle.
 */
export function useEdges(active: string) {
  const ref = useRef<HTMLElement>(null)
  const [more, setMore] = useState<keyof typeof FADES>('')
  const measure = useCallback(() => {
    const el = ref.current
    if (el === null) return
    const before = el.scrollLeft > 4
    const after = el.scrollLeft + el.clientWidth < el.scrollWidth - 4
    setMore(before && after ? 'both' : before ? 'before' : after ? 'after' : '')
  }, [])
  useEffect(() => {
    const el = ref.current
    if (el === null) return
    const tab = el.querySelector<HTMLElement>(`[data-tab="${active}"]`)
    if (tab !== null) el.scrollLeft = tab.offsetLeft - (el.clientWidth - tab.offsetWidth) / 2
    measure()
    const ro = new ResizeObserver(measure)
    ro.observe(el)
    return () => ro.disconnect()
  }, [measure, active])
  return { ref, onScroll: measure, fade: FADES[more] }
}
