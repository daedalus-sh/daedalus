import { type RefObject, useCallback, useEffect, useState } from 'react'

const FADE = {
  end: '[mask-image:linear-gradient(to_right,black_calc(100%-2.5rem),transparent)]',
  start: '[mask-image:linear-gradient(to_left,black_calc(100%-2.5rem),transparent)]',
  both: '[mask-image:linear-gradient(to_right,transparent,black_2.5rem,black_calc(100%-2.5rem),transparent)]',
}

/**
 * A row wider than its place scrolls sideways: the edge that has more fades, and the chosen one
 * (`pick`, a selector that changes with it) is brought to the middle.
 */
export function useEdges(ref: RefObject<HTMLElement | null>, pick: string) {
  const [more, setMore] = useState(false)
  const [before, setBefore] = useState(false)
  const measure = useCallback(() => {
    const el = ref.current
    if (el === null) return
    setMore(el.scrollLeft + el.clientWidth < el.scrollWidth - 4)
    setBefore(el.scrollLeft > 4)
  }, [ref])
  useEffect(() => {
    const el = ref.current
    if (el === null) return
    const centre = () => {
      const on = el.querySelector<HTMLElement>(pick)
      if (on !== null) el.scrollLeft = on.offsetLeft - (el.clientWidth - on.offsetWidth) / 2
      measure()
    }
    centre()
    // The letters come after the first picture, and are wider or narrower than what stood in.
    void document.fonts.ready.then(centre)
    const ro = new ResizeObserver(measure)
    ro.observe(el)
    return () => ro.disconnect()
  }, [ref, measure, pick])
  return {
    onScroll: measure,
    className: more ? (before ? FADE.both : FADE.end) : before ? FADE.start : undefined,
  }
}
