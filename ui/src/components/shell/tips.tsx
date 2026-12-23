import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'

const WAIT_MS = 450
/** Right after one went, the next comes at once: the pointer is reading along a row. */
const WARM_MS = 300
const EDGE = 8

type Tip = { text: string; of: DOMRect }

/**
 * Every `title` of the pages, in the app's own look: sooner than the browser's, never past the
 * window's edge, and at once for a chart's bars (`data-tip-now`). While one shows, its element's title
 * is lent to it, so that the browser does not say it a second time.
 */
export function Tips() {
  const [tip, setTip] = useState<Tip | null>(null)
  useEffect(() => {
    let lent: { el: Element; text: string } | null = null
    let timer: ReturnType<typeof setTimeout> | undefined
    let gone = 0
    let shown = false
    // The page went by under the pointer: what is under it now speaks at the next move.
    let slid = false
    const back = () => {
      clearTimeout(timer)
      if (lent !== null && !lent.el.hasAttribute('title')) lent.el.setAttribute('title', lent.text)
      lent = null
      if (shown) gone = performance.now()
      shown = false
      setTip(null)
    }
    const over = (e: PointerEvent, touch = false) => {
      if ((e.pointerType !== 'mouse' && !touch) || !(e.target instanceof Element)) return
      if (lent !== null && lent.el.contains(e.target)) {
        // A title inside what already says one speaks for itself.
        if (e.target.closest('[title]') === null || !lent.el.contains(e.target.closest('[title]')))
          return
      }
      const el = e.target.closest('[title]')
      if (lent === null && el === null) return
      back()
      const text = el?.getAttribute('title') ?? ''
      if (el === null || text === '' || el instanceof HTMLIFrameElement) return
      el.removeAttribute('title')
      lent = { el, text }
      const now = el.hasAttribute('data-tip-now') || performance.now() - gone < WARM_MS
      timer = setTimeout(
        () => {
          shown = true
          if (el.isConnected) setTip({ text, of: el.getBoundingClientRect() })
        },
        now ? 0 : WAIT_MS,
      )
    }
    const enter = (e: PointerEvent) => over(e)
    const out = (e: PointerEvent) => e.pointerType === 'mouse' && e.relatedTarget === null && back()
    // A finger has no hover: a press on a bar says it, and a second press lets go.
    const down = (e: PointerEvent) => {
      const was = shown ? lent?.el : undefined
      back()
      if (e.pointerType === 'mouse' || !(e.target instanceof Element)) return
      const bar = e.target.closest('[data-tip-now]')
      if (bar !== null && !(was?.contains(e.target) ?? false)) over(e, true)
    }
    const slide = () => {
      back()
      slid = true
    }
    const move = (e: PointerEvent) => {
      if (!slid) return
      slid = false
      over(e)
    }
    const on = { capture: true, passive: true }
    document.addEventListener('pointerover', enter)
    document.addEventListener('pointerout', out)
    document.addEventListener('pointerdown', down, on)
    document.addEventListener('keydown', back, on)
    document.addEventListener('scroll', slide, on)
    document.addEventListener('pointermove', move, on)
    return () => {
      back()
      document.removeEventListener('pointerover', enter)
      document.removeEventListener('pointerout', out)
      document.removeEventListener('pointerdown', down, on)
      document.removeEventListener('keydown', back, on)
      document.removeEventListener('scroll', slide, on)
      document.removeEventListener('pointermove', move, on)
    }
  }, [])
  return tip === null ? null : createPortal(<Said tip={tip} />, document.body)
}

/** Over its element, or under it where there is no room. */
function Said({ tip }: { tip: Tip }) {
  const box = useRef<HTMLDivElement>(null)
  const [at, setAt] = useState<{ left: number; top: number } | null>(null)
  useLayoutEffect(() => {
    const r = box.current?.getBoundingClientRect()
    if (r === undefined) return
    const middle = tip.of.left + tip.of.width / 2 - r.width / 2
    const top = tip.of.top - r.height - 6
    setAt({
      left: Math.max(EDGE, Math.min(middle, document.documentElement.clientWidth - r.width - EDGE)),
      top: top < EDGE ? tip.of.bottom + 6 : top,
    })
  }, [tip])
  return (
    <div
      ref={box}
      aria-hidden="true"
      style={at ?? { left: 0, top: 0, visibility: 'hidden' }}
      className="pointer-events-none fixed z-[96] w-max max-w-80 whitespace-pre-line rounded-[7px] bg-primary px-[9px] py-1 font-medium text-note text-primary-foreground [overflow-wrap:anywhere]"
    >
      {tip.text}
    </div>
  )
}
