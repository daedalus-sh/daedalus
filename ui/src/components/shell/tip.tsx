import { type FocusEvent, type MouseEvent, useState } from 'react'
import { createPortal } from 'react-dom'

type At = { text: string; top: number; left: number } | null

/** A name for what stands alone in the folded bar: `data-tip` on the row, always with `data-tip-always`. */
export function useBarTip() {
  const [at, setAt] = useState<At>(null)
  const show = (e: MouseEvent | FocusEvent) => {
    const el = (e.target as Element).closest<HTMLElement>('[data-tip]')
    const lone = el !== null && ('tipAlways' in el.dataset || el.getBoundingClientRect().width < 60)
    if (!lone || (e.type === 'focus' && !el.matches(':focus-visible'))) return setAt(null)
    const r = el.getBoundingClientRect()
    setAt({ text: el.dataset.tip ?? '', top: r.top + r.height / 2, left: r.right + 8 })
  }
  const hide = () => setAt(null)
  return {
    at,
    on: { onMouseOver: show, onMouseLeave: hide, onFocus: show, onBlur: hide, onClick: hide },
  }
}

export function BarTip({ at }: { at: At }) {
  if (at === null) return null
  return createPortal(
    <div
      role="tooltip"
      style={{ top: at.top, left: at.left }}
      className="fade-in pointer-events-none fixed z-[90] animate-in duration-100 -translate-y-1/2 whitespace-pre rounded-[7px] bg-primary px-[9px] py-1 text-note font-medium text-primary-foreground"
    >
      {at.text}
    </div>,
    document.body,
  )
}
