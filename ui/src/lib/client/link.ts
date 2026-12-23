// How this page stands with the server, in one place: every screen reads it
// here, and only `look` in lib/operation.ts moves it.
import { useSyncExternalStore } from 'react'
import type { Trouble } from './types.ts'

export type Link = {
  /**
   * `opening`: not heard from yet, so what shows was kept. `here`: it answers.
   * `away`: it does not, and `trouble` is why. `updated`: it answers in another
   * version than this page's. `signed-out`: it answers, and knows nobody.
   */
  at: 'opening' | 'here' | 'away' | 'updated' | 'signed-out'
  trouble: Trouble | null
  /** Whether anything may be asked yet: who may do what is known. */
  ready: boolean
  /** The oldest kept answer on this page, else when the server last answered. */
  asOf: number | null
  /** Counts the server's returns: a part that failed without it starts again. */
  returns: number
}

const START: Link = { at: 'opening', trouble: null, ready: false, asOf: null, returns: 0 }
let link = START
/** The oldest kept answer shown since the page was opened. */
let oldest: number | null = null
let heard: number | null = null
const listeners = new Set<() => void>()

export const linkNow = () => link

export function onLink(f: () => void): () => void {
  listeners.add(f)
  return () => listeners.delete(f)
}

const useful = (f: () => void) => (typeof window === 'undefined' ? () => undefined : onLink(f))
export const useLink = (): Link => useSyncExternalStore(useful, linkNow, () => START)

function set(change: Partial<Link>) {
  const next = { ...link, ...change, asOf: oldest ?? heard }
  if (Object.entries(next).every(([k, v]) => link[k as keyof Link] === v)) return
  link = next
  for (const f of [...listeners]) f()
}

/** The server answered. True when what shows was made without it. */
export function here(): boolean {
  const back = link.at === 'away' || oldest !== null
  heard = Date.now()
  oldest = null
  set({ at: 'here', trouble: null, ready: true, returns: link.returns + (back ? 1 : 0) })
  return back
}

export const lastHeard = () => heard

export const away = (trouble: Trouble) =>
  // A removed device shows nothing that was the server's.
  set({ at: 'away', trouble, ready: trouble === 'removed' ? false : link.ready })

/** What was kept says who may do what: the pages can be drawn. */
export const opened = () => set({ ready: true })
export const updated = () => set({ at: 'updated', trouble: null })
export const signedOut = () => set({ at: 'signed-out', trouble: null, ready: false })

export function showedKept(at: number) {
  oldest = Math.min(oldest ?? at, at)
  set({})
}

/** Another page: its answers have their own age. */
export function newPage() {
  oldest = null
  if (link.at === 'here') set({})
}

/** Resolves once the server has answered or is known not to. */
export function settled(): Promise<void> {
  if (link.at !== 'opening') return Promise.resolve()
  return new Promise((done) => {
    const off = onLink(() => {
      if (link.at === 'opening') return
      off()
      done()
    })
  })
}

/** For tests: a page just opened. */
export function reset() {
  link = START
  oldest = null
  heard = null
}
