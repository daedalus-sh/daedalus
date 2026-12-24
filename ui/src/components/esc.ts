import { type KeyboardEvent as Pressed, useEffect, useRef } from 'react'
import { leaveField } from './focus-back'

/**
 * Esc for what a page has open or chosen. The frame's own Esc goes a page up, so this one takes the
 * key first; a panel, a menu or a field that is open is before both.
 */
export function useEsc(on: boolean, act: () => void) {
  const now = useRef(act)
  now.current = act
  useEffect(() => {
    if (!on) return
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented) return
      if (e.target instanceof Element && e.target.closest('input,textarea,[role=dialog]')) return
      if (document.querySelector('[role=dialog],[role=menu],[role=listbox]')) return
      e.preventDefault()
      now.current()
    }
    window.addEventListener('keydown', key, true)
    return () => window.removeEventListener('keydown', key, true)
  }, [on])
}

/** Esc in a field of a form that was opened: the form's `onKeyDown`. */
export const escOut = (act: () => void) => (e: Pressed) => {
  if (e.key !== 'Escape' || e.defaultPrevented) return
  e.preventDefault()
  e.stopPropagation()
  act()
}

/** A field saved on leaving it: Enter leaves it, and Esc puts back what is kept, so nothing is saved. */
export const keepOrBack =
  (value: string, saved: string, set: (v: string) => void) => (e: Pressed<HTMLInputElement>) => {
    // What cannot be saved is not left either.
    if (e.key === 'Enter' && e.currentTarget.getAttribute('aria-invalid') !== 'true')
      leaveField(e.currentTarget)
    if (e.key !== 'Escape' || value === saved) return
    e.preventDefault()
    e.stopPropagation()
    set(saved)
  }
