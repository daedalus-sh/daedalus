import { type FocusEvent, type MouseEvent, useState } from 'react'
import { createPortal } from 'react-dom'

type At = { text: string; top: number; left: number; peek: boolean } | null

/** What every name under the pointer looks like, here and over the pages (tips.tsx). */
export const TIP =
  'fade-in pointer-events-none fixed animate-in rounded-[7px] bg-primary px-[9px] py-1 font-medium text-note text-primary-foreground duration-100'

/** A name for what stands alone in the folded bar: `data-tip` on the row, always with `data-tip-always`. */
export function useBarTip(peek: boolean) {
  const [at, setAt] = useState<At>(null)
  const show = (e: MouseEvent | FocusEvent) => {
    const el = (e.target as Element).closest<HTMLElement>('[data-tip]')
    const lone = el !== null && ('tipAlways' in el.dataset || el.getBoundingClientRect().width < 60)
    if (!lone || (e.type === 'focus' && !el.matches(':focus-visible'))) return setAt(null)
    const r = el.getBoundingClientRect()
    setAt({ text: el.dataset.tip ?? '', top: r.top + r.height / 2, left: r.right + 8, peek })
  }
  const hide = () => setAt(null)
  return {
    // One measured before the bar opened or folded is about a row that has moved.
    at: at?.peek === peek ? at : null,
    on: { onMouseOver: show, onMouseLeave: hide, onFocus: show, onBlur: hide, onClick: hide },
  }
}

export function BarTip({ at }: { at: At }) {
  if (at === null) return null
  return createPortal(
    <div
      role="tooltip"
      style={{ top: at.top, left: at.left }}
      className={`${TIP} z-[90] -translate-y-1/2 whitespace-pre`}
    >
      {at.text}
    </div>,
    document.body,
  )
}
