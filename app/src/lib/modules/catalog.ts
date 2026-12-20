/**
 * What installing or removing a catalog entry would take, said before the
 * switch reaches the draft (/catalog, wave 6.6.6).
 *
 * The facts are the export's (agent/src/service/web/infrastructure/catalog.rs).
 * Installing is refused while a need it cannot run without is unmet and not
 * on its way in the draft; removing is refused while something that is on
 * cannot run without it, never a silent cascade. Removal keeps what the
 * entry stored (spec 2: uninstall retains persistent resources), and says
 * what. A package is a preview over its members' existing switches
 * (nix/lib/manifest/package.nix): explicit choices are kept, a member that
 * something else needs stays, and the accepted edits land in one Apply.
 */

import type { Catalog, CatalogEntry, CatalogNeed, SetupStep } from '../../server/catalog'
import type { ModuleSwitch } from '../module-switch'

export type Shelf = { id: string; entry: CatalogEntry }

/** Apps, connectors and packages, each by name. */
export function shelves(catalog: Catalog): {
  apps: Shelf[]
  connectors: Shelf[]
  packages: Shelf[]
} {
  const all = Object.entries(catalog.entries)
    .map(([id, entry]) => ({ id, entry }))
    .sort((a, b) => a.entry.name.localeCompare(b.entry.name) || a.id.localeCompare(b.id))
  return {
    apps: all.filter((s) => s.entry.form !== 'connector' && s.entry.form !== 'package'),
    connectors: all.filter((s) => s.entry.form === 'connector'),
    packages: all.filter((s) => s.entry.form === 'package'),
  }
}

/** Running, and as the next Apply would build it. */
export function stateOf(
  id: string,
  entry: CatalogEntry,
  switches: ModuleSwitch[],
): { running: boolean; desired: boolean; structural: boolean } {
  const sw = switches.find((s) => s.id === id)
  const running = sw?.running ?? entry.enabled
  return { running, desired: sw?.desired ?? running, structural: sw?.structural ?? false }
}

/** A need met now, or on its way: a module the draft switches on. */
function needMet(n: CatalogNeed, switches: ModuleSwitch[]): boolean {
  if (n.met === true) return true
  if (n.kind === 'module') return switches.find((s) => s.id === n.target)?.desired === true
  return false
}

export type InstallPreview = {
  runs: string[]
  units: string[]
  /** Needs it cannot run without, unmet: the install is refused. */
  unmet: CatalogNeed[]
  /** Needs it runs without, losing what each reason says. */
  degraded: CatalogNeed[]
  /** A machine's capability: the box cannot see it from here. */
  unknown: CatalogNeed[]
  setup: SetupStep[]
  refused: boolean
}

export function installPreview(entry: CatalogEntry, switches: ModuleSwitch[]): InstallPreview {
  const open = entry.needs.filter((n) => n.met !== null && !needMet(n, switches))
  const unmet = open.filter((n) => n.missing === 'block')
  return {
    runs: entry.impact.runs,
    units: entry.impact.units,
    unmet,
    degraded: open.filter((n) => n.missing !== 'block'),
    unknown: entry.needs.filter((n) => n.met === null),
    setup: entry.setup,
    refused: unmet.length > 0,
  }
}

/** An entry that is on and needs `id`, and how. */
export type Dependent = { id: string; name: string; need: CatalogNeed }

/** The entries that are on and need `id`, through a module or a role it fills. */
export function dependentsOf(id: string, catalog: Catalog): Dependent[] {
  return Object.entries(catalog.entries).flatMap(([other, e]) =>
    other === id || !e.enabled
      ? []
      : e.needs.filter((n) => n.by === id).map((need) => ({ id: other, name: e.name, need })),
  )
}

export type RemovePreview = {
  runs: string[]
  units: string[]
  retained: CatalogEntry['retained']
  blocking: Dependent[]
  degrading: Dependent[]
  refused: boolean
}

export function removePreview(id: string, catalog: Catalog): RemovePreview | null {
  const entry = catalog.entries[id]
  if (entry === undefined) return null
  const deps = dependentsOf(id, catalog)
  const blocking = deps.filter((d) => d.need.missing === 'block')
  return {
    runs: entry.impact.runs,
    units: entry.impact.units,
    retained: entry.retained,
    blocking,
    degrading: deps.filter((d) => d.need.missing !== 'block'),
    refused: blocking.length > 0,
  }
}

/** Whether removal keeps anything at all. */
export function keepsData(r: CatalogEntry['retained']): boolean {
  return r.state.length + r.databases.length + r.slots.length > 0
}

export type PackageDiff = {
  /** Member → the value the draft would get. */
  changes: Record<string, boolean>
  /** Members kept on because something outside the package needs them. */
  retained: Record<string, string[]>
  /** Members whose own switch the operator already moved: left as chosen. */
  explicit: string[]
}

/**
 * package.nix over the draft: every member requested `enable`, unless the
 * operator moved its switch already; a member something else that is on
 * still needs stays on; only what differs from the draft is a change.
 */
export function packageDiff(
  id: string,
  catalog: Catalog,
  switches: ModuleSwitch[],
  enable: boolean,
): PackageDiff | null {
  const pkg = catalog.entries[id]
  if (pkg === undefined || pkg.form !== 'package') return null
  const members = pkg.parts
  const desired = (m: string) =>
    switches.find((s) => s.id === m)?.desired ?? catalog.entries[m]?.enabled ?? false
  const explicit = members.filter((m) => switches.find((s) => s.id === m)?.switched === true)
  const requested: Record<string, boolean> = {}
  for (const m of members) requested[m] = explicit.includes(m) ? desired(m) : enable
  const retained: Record<string, string[]> = {}
  for (const m of members) {
    if (requested[m] !== false) continue
    const users = dependentsOf(m, catalog)
      .filter((d) => !members.includes(d.id))
      .map((d) => d.id)
    if (users.length > 0) retained[m] = [...new Set(users)].sort()
  }
  const changes: Record<string, boolean> = {}
  for (const m of members) {
    const value = retained[m] !== undefined ? true : requested[m] === true
    if (value !== desired(m)) changes[m] = value
  }
  return { changes, retained, explicit }
}

/** How far the setup is: steps the box sees done, and the first that is not. */
export function setupProgress(steps: SetupStep[]): {
  done: number
  total: number
  next: SetupStep | null
} {
  const done = steps.filter((s) => s.state === 'provided').length
  return {
    done,
    total: steps.length,
    next: steps.find((s) => s.state !== 'provided') ?? null,
  }
}
