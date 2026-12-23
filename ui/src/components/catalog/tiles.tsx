import type { ModuleSwitch } from '../../lib/module-switch'
import {
  installPreview,
  keepsData,
  packageDiff,
  removePreview,
  type Shelf,
} from '../../lib/modules/catalog'
import type { Catalog, CatalogNeed } from '../../lib/operation-types'
import { CELL_QUIET } from '../table'

// The catalog's three preview tiles: what installing an entry takes, what
// removing it keeps, and what a package changes in its members (wave 6.6.6).

const TILE = 'flex flex-col gap-2 rounded-xl border border-hairline px-4 py-3 text-ui'

export function needWords(n: CatalogNeed): string {
  const what = n.kind === 'capability' ? `a machine offering ${n.target}` : n.target
  return n.by !== null && n.by !== n.target ? `${what} (from ${n.by})` : what
}

function list(items: string[], none: string) {
  return items.length === 0 ? <span className={CELL_QUIET}>{none}</span> : items.join(', ')
}

export function InstallTile({ shelf, switches }: { shelf: Shelf; switches: ModuleSwitch[] }) {
  const p = installPreview(shelf.entry, switches)
  return (
    <div className={TILE}>
      <span>
        Starts:{' '}
        {list(
          [...p.runs.map((r) => `${r} (container)`), ...p.units.map((u) => `${u} (unit)`)],
          'nothing it runs',
        )}
      </span>
      {p.unmet.length > 0 && (
        <span className="text-danger-ink">
          Refused: it cannot run without {p.unmet.map(needWords).join(', ')}. Install or switch that
          on first.
        </span>
      )}
      {p.degraded.length > 0 && (
        <span>
          Runs without: {p.degraded.map((n) => `${needWords(n)} (${n.reason})`).join('; ')}
        </span>
      )}
      {p.unknown.length > 0 && (
        <span>Needs a machine to offer: {p.unknown.map((n) => n.target).join(', ')}</span>
      )}
      {p.setup.length > 0 && (
        <span>After the Apply, {String(p.setup.length)} setup step(s) below are yours to do.</span>
      )}
      <span className={CELL_QUIET}>
        Predicted from the module’s manifest. What Apply starts is its own report, after it runs.
      </span>
    </div>
  )
}

export function RemoveTile({ id, catalog }: { id: string; catalog: Catalog }) {
  const p = removePreview(id, catalog)
  if (p === null) return null
  const kept = [
    ...p.retained.state.map((s) => `${s} (state)`),
    ...p.retained.databases.map((d) => `${d} (database)`),
    ...p.retained.slots.map((s) => `${s} (vault file)`),
  ]
  return (
    <div className={TILE}>
      <span>
        Stops:{' '}
        {list(
          [...p.runs.map((r) => `${r} (container)`), ...p.units.map((u) => `${u} (unit)`)],
          'nothing it runs',
        )}
      </span>
      <span>
        Keeps: {list(kept, 'nothing: it stores no state, database or vault file')}
        {keepsData(p.retained) && '. Installing it again finds them where they were.'}
      </span>
      {p.blocking.length > 0 && (
        <span className="text-danger-ink">
          Refused: {p.blocking.map((d) => d.name).join(', ')} cannot run without it. Remove those
          first, or keep this.
        </span>
      )}
      {p.degrading.length > 0 && (
        <span>
          Keeps running without it:{' '}
          {p.degrading.map((d) => `${d.name} (${d.need.reason})`).join('; ')}
        </span>
      )}
    </div>
  )
}

export function PackageTile({
  id,
  catalog,
  switches,
  enable,
}: {
  id: string
  catalog: Catalog
  switches: ModuleSwitch[]
  enable: boolean
}) {
  const d = packageDiff(id, catalog, switches, enable)
  if (d === null) return null
  const name = (m: string) => catalog.entries[m]?.name ?? m
  const changes = Object.entries(d.changes)
  return (
    <div className={TILE}>
      <span>
        Changes:{' '}
        {list(
          changes.map(([m, on]) => `${name(m)} ${on ? 'on' : 'off'}`),
          'nothing: every member is already as asked',
        )}
      </span>
      {Object.entries(d.retained).map(([m, users]) => (
        <span key={m}>
          {name(m)} stays on: {users.map(name).join(', ')} need it.
        </span>
      ))}
      {d.explicit.length > 0 && <span>Left as you chose: {d.explicit.map(name).join(', ')}.</span>}
      <span className={CELL_QUIET}>All the changes land together, in the next Apply.</span>
    </div>
  )
}
