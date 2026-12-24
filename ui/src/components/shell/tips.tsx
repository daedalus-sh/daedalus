import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { TIP } from './tip'

const WAIT_MS = 450
/** Right after one went, the next comes at once: the pointer is reading along a row. */
const WARM_MS = 300
const EDGE = 8

/** Wider than this it is a row: its label stands where the pointer is, not at the row's middle. */
const WIDE = 200

type Tip = { text: string; of: DOMRect; x: number }

/** What is under the pointer and too long for its place, which nothing else says whole. */
function cutAt(at: Element): HTMLElement | null {
  let el: Element | null = at
  for (let i = 0; el !== null && i < 3; i++, el = el.parentElement)
    if (
      el instanceof HTMLElement &&
      ((el.scrollWidth > el.clientWidth && getComputedStyle(el).textOverflow === 'ellipsis') ||
        (el.scrollHeight > el.clientHeight + 2 && getComputedStyle(el).webkitLineClamp !== 'none'))
    )
      return el
  return null
}

/**
 * Every `title` of the pages, in the app's own look: sooner than the browser's, never past the
 * window's edge, and at once for a chart's bars (`data-tip-now`). While one shows, its element's title
 * is lent to it, so that the browser does not say it a second time. Text cut short says itself whole.
 */
export function Tips() {
  const [tip, setTip] = useState<Tip | null>(null)
  useEffect(() => {
    let lent: { el: Element; text: string; title: boolean } | null = null
    let timer: ReturnType<typeof setTimeout> | undefined
    let gone = 0
    let shown = false
    let x = 0
    // The page went by under the pointer: what is under it now speaks at the next move.
    let slid = false
    const back = () => {
      clearTimeout(timer)
      if (lent?.title && !lent.el.hasAttribute('title')) lent.el.setAttribute('title', lent.text)
      lent = null
      if (shown) gone = performance.now()
      shown = false
      setTip(null)
    }
    const over = (e: PointerEvent, touch = false) => {
      if ((e.pointerType !== 'mouse' && !touch) || !(e.target instanceof Element)) return
      x = e.clientX
      if (lent?.el.contains(e.target)) {
        // A title inside what already says one speaks for itself.
        if (e.target.closest('[title]') === null || !lent.el.contains(e.target.closest('[title]')))
          return
      }
      const titled = e.target.closest('[title]')
      const el = titled ?? cutAt(e.target)
      if (lent === null && el === null) return
      back()
      const text =
        titled?.getAttribute('title') ?? (el as HTMLElement | null)?.innerText.trim() ?? ''
      if (el === null || text === '' || el instanceof HTMLIFrameElement) return
      el.removeAttribute('title')
      lent = { el, text, title: titled !== null }
      const now = el.hasAttribute('data-tip-now') || performance.now() - gone < WARM_MS
      timer = setTimeout(
        () => {
          shown = true
          if (el.isConnected) setTip({ text, of: el.getBoundingClientRect(), x })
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
      x = e.clientX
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
    const middle = (tip.of.width > WIDE ? tip.x : tip.of.left + tip.of.width / 2) - r.width / 2
    const room = document.documentElement.clientHeight - r.height - EDGE
    const over = tip.of.top - r.height - 6
    const top = over >= EDGE ? over : Math.max(EDGE, Math.min(tip.of.bottom + 6, room))
    setAt({
      left: Math.max(EDGE, Math.min(middle, document.documentElement.clientWidth - r.width - EDGE)),
      top,
    })
  }, [tip])
  return (
    <div
      ref={box}
      aria-hidden="true"
      style={at ?? { left: 0, top: 0, visibility: 'hidden' }}
      className={`${TIP} z-[96] w-max ${tip.text.length > 240 ? 'max-w-[32rem]' : 'max-w-80'} whitespace-pre-line [overflow-wrap:anywhere]`}
    >
      {tip.text}
    </div>
  )
}
