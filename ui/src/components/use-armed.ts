import { type KeyboardEvent as KeyPress, useCallback, useEffect, useRef, useState } from 'react'

// The first half of every two-step button: armed, and disarmed again on its
// own after `ms` if nobody confirms. A press that costs something shows its
// cost first and must not stay loaded while the operator looks away — which
// is the whole of what this holds. Re-arming the same key does not restart
// the clock; arming a different one does.

/** One armed thing out of many, by key — `null` when nothing is armed. */
export function useArmedKey<K>(ms: number): [K | null, (key: K) => void, () => void] {
  const [armed, setArmed] = useState<K | null>(null)

  useEffect(() => {
    if (armed === null) return
    const t = setTimeout(() => {
      setArmed(null)
    }, ms)
    // Esc takes the press back, and nothing else: no dialog closes, no page goes up.
    const esc = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented) return
      e.preventDefault()
      setArmed(null)
    }
    window.addEventListener('keydown', esc, true)
    return () => {
      clearTimeout(t)
      window.removeEventListener('keydown', esc, true)
    }
  }, [armed, ms])

  const arm = useCallback((key: K) => {
    setArmed(() => key)
  }, [])
  const disarm = useCallback(() => {
    setArmed(null)
  }, [])
  return [armed, arm, disarm]
}

/** A single control's armed state. */
export function useArmed(ms: number): [boolean, () => void, () => void] {
  const [armed, armKey, disarm] = useArmedKey<true>(ms)
  const arm = useCallback(() => {
    armKey(true)
  }, [armKey])
  return [armed !== null, arm, disarm]
}

/**
 * The button a question takes the place of. When the question is gone and the keyboard with it, the
 * keyboard is back on this button, as soon as it can be pressed.
 */
export function useOpener(armed: boolean, ready = true) {
  const ref = useRef<HTMLButtonElement>(null)
  const owed = useRef(false)
  useEffect(() => {
    if (armed) {
      owed.current = true
      return
    }
    // It may come back only with the page's next answer.
    if (!owed.current || !ready || ref.current === null) return
    owed.current = false
    if (document.activeElement === document.body) ref.current.focus({ preventScroll: true })
  })
  return ref
}

/** A form's keys: Escape leaves it, as Cancel does. */
export const leaveOnEscape = (leave: () => void) => (e: KeyPress) => {
  if (e.key !== 'Escape' || e.defaultPrevented) return
  e.preventDefault()
  leave()
}

/** The one a form or a question starts on. */
export const startHere = (el: HTMLElement | null) => el?.focus({ preventScroll: true })

/** For what opens over the page without a button of its own: closed, the keyboard is where it was. */
export function useBackTo() {
  const [from] = useState(() => (typeof document === 'undefined' ? null : document.activeElement))
  return (e: Event) => {
    e.preventDefault()
    const held = document.activeElement
    // Another place has the keyboard already: it stays there.
    if (held !== null && held !== document.body && held.isConnected) return
    if (from instanceof HTMLElement && from.isConnected) from.focus({ preventScroll: true })
  }
}
