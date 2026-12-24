/** The answer may be drawn a little after the work is over. */
const DRAWN_MS = 3_000
/** The one press that is being looked after: the next one ends it. */
let end = () => {}
const NEXT = 'a[href],button:not(:disabled,[data-explain])'

/**
 * Where the keyboard is when a button is pressed, to come back to when the work is over: that
 * button, or, when it went with what it removed, what now stands in its place. Never a field: on a
 * phone it would open the keys.
 */
export function keepPlace(el: Element | null): () => void {
  end()
  if (el === null || el === document.body) return () => undefined
  const up: { at: Element; nth: number }[] = []
  for (let e = el; e.parentElement !== null && e !== document.body; e = e.parentElement)
    up.push({ at: e.parentElement, nth: [...e.parentElement.children].indexOf(e) })
  const put = () => {
    const held = document.activeElement
    if (held !== null && held !== document.body) return
    if (el.isConnected) {
      if (el instanceof HTMLElement) el.focus({ preventScroll: true })
      return
    }
    for (const [i, { at, nth }] of up.entries()) {
      // Further out it is another part of the page.
      if (at === document.body || (at.tagName === 'MAIN' && i > 0)) return
      if (!at.isConnected) continue
      const near = at.children[Math.min(nth, at.children.length - 1)]
      const next = near?.matches(NEXT)
        ? near
        : (near?.querySelector(NEXT) ?? at.querySelector(NEXT))
      if (next instanceof HTMLElement) return next.focus({ preventScroll: true })
    }
  }
  return () => {
    // A question that went gives the keyboard to the button it stood for: that one is first.
    let soon: ReturnType<typeof setTimeout> | undefined
    const later = () => {
      clearTimeout(soon)
      soon = setTimeout(put, 50)
    }
    end()
    if (el.isConnected) put()
    later()
    const seen = new MutationObserver(later)
    seen.observe(document.body, { childList: true, subtree: true })
    const over = setTimeout(() => end(), DRAWN_MS)
    end = () => {
      clearTimeout(soon)
      clearTimeout(over)
      seen.disconnect()
    }
  }
}
