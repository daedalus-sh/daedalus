import { useCallback, useEffect, useRef, useState } from 'react'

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
 * The keyboard's way back: put on the button that asked. Once the question (or the work after it) is
 * over and nothing else has the focus, the button has it again.
 */
export function useBack(on: boolean) {
  const button = useRef<HTMLButtonElement>(null)
  const was = useRef(on)
  useEffect(() => {
    if (was.current && !on && document.activeElement === document.body)
      button.current?.focus({ preventScroll: true })
    was.current = on
  }, [on])
  return button
}
