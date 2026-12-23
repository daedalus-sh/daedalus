import type { Owner, Verdict } from '../host/controller/generated'
import type { AppListRow } from './apps/replies'
import type { ModuleSwitch } from './module-switch'
import type { ModuleManifest } from './modules/manifest'
import { itemsOf, PLACES } from './places'

/** Something with an address of its own that people open. */
export type Tile = { owner: Owner; href: string | null; down: boolean }

/** How many Home shows before "Show all". */
export const FEW = 8

/**
 * Your apps for Home: one of each kind of service and your first own ones, then the rest. The order
 * is the map's, so a tile stays where it is.
 */
export function tilesOf(
  apps: readonly AppListRow[],
  switches: readonly ModuleSwitch[],
  verdict: Verdict | null,
  modules: readonly ModuleManifest[],
): Tile[] {
  const said = new Map(verdict?.services.map((s) => [`${s.owner.kind} ${s.owner.id}`, s]))
  const own = apps
    .filter((a) => !a.managedInNix)
    .map(
      (a): Tile => ({
        owner: { kind: 'app', id: a.name, name: a.name },
        href: a.stage === 'off' || a.isNew ? null : `https://${a.hostname}`,
        down: said.get(`app ${a.name}`)?.status === 'down',
      }),
    )
  const on = new Map(switches.filter((s) => s.running && s.web.length > 0).map((s) => [s.id, s]))
  const seen = new Set<string>()
  const kinds = itemsOf(PLACES.find((p) => p.id === 'apps') ?? (PLACES[0] as never), modules).map(
    ({ pages }) =>
      pages.flatMap((p) =>
        p.fronts.flatMap((id): Tile[] => {
          const host = on.get(id)?.web[0]?.hostname
          if (host === undefined || seen.has(id) || id.endsWith('-mcp')) return []
          seen.add(id)
          const s = said.get(`module ${id}`)
          return [
            {
              owner: { kind: 'module', id, name: s?.owner.name ?? p.label },
              href: `https://${host}`,
              down: s?.status === 'down',
            },
          ]
        }),
      ),
  )
  const firsts = kinds.flatMap((k) => k.slice(0, 1))
  const half = Math.max(FEW / 2, FEW - own.length)
  const head = [...firsts.slice(0, half), ...own.slice(0, FEW - Math.min(firsts.length, half))]
  return [...head, ...[...own, ...kinds.flat()].filter((t) => !head.includes(t))]
}
