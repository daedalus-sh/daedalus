import { useLoaderData } from '@tanstack/react-router'
import { useCallback, useEffect, useMemo, useSyncExternalStore } from 'react'
import { isDotted, type ModuleManifest } from '../lib/modules/manifest'
import type { Page } from '../lib/places'
import { fetchTabStatus } from '../server/tab-status'
import { usePoll } from './poll'

// Which pages have something that does not answer, for the dots of the bar and of a tab row. One
// answer per module, shared by whoever draws it and kept across pages: a failed read keeps the last.

const FRESH_MS = 30_000
const status = new Map<string, boolean | null>()
const asked = new Map<string, number>()
const listeners = new Set<() => void>()
let version = 0

async function ask(module: string): Promise<void> {
  if (Date.now() - (asked.get(module) ?? 0) < FRESH_MS) return
  asked.set(module, Date.now())
  const answer = await fetchTabStatus({ data: { module } }).catch(() => null)
  if (answer === null) return
  for (const [tab, up] of Object.entries(answer)) status.set(`${module}/${tab}`, up)
  version++
  for (const l of listeners) l()
}

const subscribe = (l: () => void) => {
  listeners.add(l)
  return () => {
    listeners.delete(l)
  }
}

export const NO_MODULES: readonly ModuleManifest[] = []

/** The pages this server offers, as the controller decided them. */
export function useModules(): readonly ModuleManifest[] {
  return useLoaderData({ from: '__root__', select: (d) => d.modules }) ?? NO_MODULES
}

/** Asks for the pages' modules, then every minute; says whether one of some pages is down. */
export function useDown(
  pages: readonly Page[],
  modules: readonly ModuleManifest[],
): (some: readonly Page[]) => boolean {
  const wanted = useMemo(() => {
    const ids = new Set(pages.map((p) => (p.tab ?? p.key).split('/')[0]))
    return modules.filter((m) => ids.has(m.id) && m.tabs.some(isDotted)).map((m) => m.id)
  }, [pages, modules])
  const all = useCallback(async () => {
    await Promise.all(wanted.map(ask))
  }, [wanted])
  useEffect(() => {
    void all()
  }, [all])
  usePoll(all, 60_000, wanted.length > 0)
  useSyncExternalStore(subscribe, () => version)
  return (some) => some.some((p) => p.off !== true && status.get(p.tab ?? p.key) === false)
}
