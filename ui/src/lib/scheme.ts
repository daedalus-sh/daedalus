/**
 * The scheme in force — `light` or `dark` — resolved from the operator's
 * stored choice, which may be `system`.
 *
 * `system` is the one case the server cannot answer: the OS preference lives
 * in the browser. Before hydration the inline THEME_BOOT script in
 * routes/__root.tsx resolves it onto `<html data-theme>` so the first paint
 * is right; after hydration THIS is what resolves it, so React's own idea of
 * the attribute agrees with the DOM. It has to: React owns `data-theme`,
 * and any re-render of the document — a failed hydration regenerating the
 * tree, a route change — writes React's value back. If that value were the
 * server's guess ("dark"), every click on the rail would flip a light system
 * back to dark.
 *
 * `useSyncExternalStore` rather than an effect because it has the two
 * snapshots this needs — the "server" one (see below for why it is not
 * simply the guess) and the client one (the real answer) — and it re-renders
 * when the OS preference changes under an open tab.
 */

import { useSyncExternalStore } from 'react'
import type { Scheme } from './theme'

export type ResolvedScheme = 'light' | 'dark'

/* The same question THEME_BOOT asks, so the two can never disagree. */
const LIGHT = '(prefers-color-scheme: light)'

function subscribe(onChange: () => void): () => void {
  const query = matchMedia(LIGHT)
  query.addEventListener('change', onChange)
  return () => {
    query.removeEventListener('change', onChange)
  }
}

/** What the server renders for a choice it cannot resolve. */
function serverScheme(choice: Scheme): ResolvedScheme {
  return choice === 'system' ? 'dark' : choice
}

/** The real answer, available only where `matchMedia` is. */
function browserScheme(choice: Scheme): ResolvedScheme {
  if (choice !== 'system') return choice
  return matchMedia(LIGHT).matches ? 'light' : 'dark'
}

export function useResolvedScheme(choice: Scheme): ResolvedScheme {
  return useSyncExternalStore(
    subscribe,
    () => browserScheme(choice),
    // The "server" snapshot has to answer for two different moments, and they
    // want different things. On the server there is no OS preference to read,
    // so it is the guess. But React also calls this during HYDRATION, in the
    // browser — and by then THEME_BOOT has already replaced the guess on
    // `<html data-theme>` with the real answer. Returning the guess there
    // disagrees with the DOM on every machine whose preference is not `dark`:
    // one failed hydration of the whole document per page load, easy to
    // mistake for a baseline and so masking every hydration bug after it.
    () => (typeof document === 'undefined' ? serverScheme(choice) : browserScheme(choice)),
  )
}
