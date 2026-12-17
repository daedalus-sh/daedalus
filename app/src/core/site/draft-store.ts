import { createHash } from 'node:crypto'
import type { Ctx } from '../ctx'

// The site draft's one interface (Daedalus 1.0 wave 6.5.3).
//
// Every reader and writer of the draft goes through `draftStore`: the
// settings forms (core/site/index.ts), the module switches, rosters and
// hidden projects built on them, the Apply that consumes it
// (host/apply-flow.ts reads `siteEdit`) and the discard every door shares
// (browser, MCP `apply.discard`, phone). Where it lives is the host's choice
// (/export/draft.json, `fleet.daedalus.siteDraft`):
//
//   settings  the `site.draft` row in the app's Postgres, as before;
//   store     the controller's store, behind `site.draft.*` (agent store
//             crate `draft`).
//
// Both answer the same two calls. A read returns the stored value and a
// revision; a write names the revision it was read at and is refused (false)
// when another write landed in between, so a second tab, an MCP discard or a
// phone edit never silently drops the first. In the store the revision is
// the store's counter; in the setting it is the digest of the stored value,
// checked just before the write.
//
// **The handoff.** When the host asks for `store` and the setting still holds
// a draft, the first access moves it: `begin_store` pauses the store's
// writes, `import` lands the draft and makes the store its owner in one step,
// and only then is the setting replaced by a marker that names the store.
// The way back is the mirror: the marker in the setting means the store
// holds the draft; `begin_legacy` pauses it, the latest revision is written
// back into the setting, and `release` empties the store. Each step is safe
// to repeat after a crash: the store keeps the digest each move landed, and
// a marker is written only after the store confirmed. A box that never used
// the store never holds a marker, so the `settings` path makes no controller
// call at all.
//
// Never logged: the document. Only owners, revisions and digests.

/** The setting's key (lib/repo/settings.ts SETTING_KEYS.siteDraft). */
const KEY = 'site.draft'

/** What the setting holds once the store owns the draft. Not a site document. */
type Marker = { daedalusDraft: 'store'; generation: number; sha256: string }

const isMarker = (v: unknown): v is Marker =>
  typeof v === 'object' &&
  v !== null &&
  (v as Record<string, unknown>).daedalusDraft === 'store' &&
  typeof (v as Record<string, unknown>).generation === 'number' &&
  typeof (v as Record<string, unknown>).sha256 === 'string'

const anything = (_: unknown): _ is unknown => true

export type StoredDraft = {
  /** Opaque: hand it back to `write`. */
  revision: string
  /** The stored value, undecoded; null when there is none. */
  value: unknown
}

export type DraftStore = {
  where: 'settings' | 'store'
  read(): Promise<StoredDraft>
  /** Replace the draft, or drop it (null). False: it moved since `revision`. */
  write(revision: string, value: unknown, actor: string): Promise<boolean>
}

export class DraftMoving extends Error {
  constructor(what: string) {
    super(`the site draft is moving (${what}); try again in a moment`)
    this.name = 'DraftMoving'
  }
}

/** The JSON text a value is moved as, and its digest: one function, both sides. */
function text(value: unknown): string | null {
  return value === undefined || value === null ? null : JSON.stringify(value)
}
export function digestOf(body: string | null): string {
  return body === null ? 'absent' : createHash('sha256').update(body, 'utf8').digest('hex')
}

type Deps = Pick<Ctx, 'controller' | 'store'> & {
  /** Where the host wants the draft. Read from /export/draft.json when absent. */
  wanted?: () => Promise<'settings' | 'store'>
}

async function wantedOwner(deps: Deps): Promise<'settings' | 'store'> {
  if (deps.wanted) return deps.wanted()
  const { draftExport } = await import('../../host/contract/domains/draft')
  return (await draftExport()).owner
}

function settingsStore(deps: Deps): DraftStore {
  const read = async (): Promise<StoredDraft> => {
    const raw = await deps.store.read(KEY, anything)
    const value = raw === undefined ? null : raw
    return { revision: `l:${digestOf(text(value))}`, value }
  }
  return {
    where: 'settings',
    read,
    async write(revision, value, _actor) {
      if ((await read()).revision !== revision) return false
      if (value === null || value === undefined) await deps.store.delete(KEY)
      else await deps.store.write(KEY, value)
      return true
    },
  }
}

function controllerStore(deps: Deps): DraftStore {
  return {
    where: 'store',
    async read() {
      const d = await deps.controller.call('site.draft.read')
      if (d.owner !== 'store') throw new DraftMoving(d.owner)
      return {
        revision: `s:${d.revision}`,
        value: d.document === null ? null : (JSON.parse(d.document) as unknown),
      }
    },
    async write(revision, value, actor) {
      const expected = Number(revision.startsWith('s:') ? revision.slice(2) : Number.NaN)
      if (!Number.isSafeInteger(expected)) return false
      const r = await deps.controller.call('site.draft.write', {
        expected,
        document: text(value),
        actor,
      })
      if (r.outcome === 'not_owner') throw new DraftMoving(r.owner)
      return r.outcome === 'written'
    },
  }
}

/** One handoff at a time in this process. */
const SLOT = Symbol.for('daedalus.site-draft.handoff')
function serial<T>(work: () => Promise<T>): Promise<T> {
  const g = globalThis as unknown as Record<symbol, Promise<unknown> | undefined>
  const tail = (g[SLOT] ?? Promise.resolve()).catch(() => undefined).then(work)
  g[SLOT] = tail
  return tail
}

/** Move the setting's draft into the store; returns once the store owns it. */
async function moveIn(deps: Deps, actor: string): Promise<void> {
  const raw = await deps.store.read(KEY, anything)
  if (isMarker(raw)) {
    const d = await deps.controller.call('site.draft.read')
    if (d.owner === 'store') return
    throw new DraftMoving(`the setting names the store, which is ${d.owner}`)
  }
  const body = text(raw)
  const sha256 = digestOf(body)
  const begun = await deps.controller.call('site.draft.handoff', { step: 'begin_store' })
  if (begun.owner === 'store') {
    // An import that landed before a crash: finish the setting's side, but
    // only if the store holds what this setting still holds.
    const d = await deps.controller.call('site.draft.read')
    if (d.imported !== sha256) {
      throw new DraftMoving('the store and the setting both hold a draft; nothing was replaced')
    }
  } else if (begun.owner === 'moving-in') {
    await deps.controller.call('site.draft.handoff', {
      step: 'import',
      generation: begun.generation,
      document: body ?? undefined,
      sha256,
      actor,
    })
  } else {
    throw new DraftMoving(begun.owner)
  }
  const marker: Marker = { daedalusDraft: 'store', generation: begun.generation, sha256 }
  await deps.store.write(KEY, marker)
}

/** The way back: the store's latest revision into the setting, then release. */
async function moveOut(deps: Deps): Promise<void> {
  const raw = await deps.store.read(KEY, anything)
  if (!isMarker(raw)) return
  const begun = await deps.controller.call('site.draft.handoff', { step: 'begin_legacy' })
  if (begun.owner !== 'moving-out') {
    throw new DraftMoving(`the setting names the store, which is ${begun.owner}`)
  }
  const d = await deps.controller.call('site.draft.read')
  if (d.document === null) await deps.store.delete(KEY)
  else await deps.store.write(KEY, JSON.parse(d.document) as unknown)
  // Read back what the setting now holds. Postgres keeps jsonb with its own
  // key order, so the two are compared as values; the store is then told
  // the digest of its own bytes, which it checks against the revision it
  // still holds (nothing can write it while it is moving out).
  const held = await deps.store.read(KEY, anything)
  const want = d.document === null ? null : (JSON.parse(d.document) as unknown)
  if (canonical(held === undefined ? null : held) !== canonical(want)) {
    throw new DraftMoving('the setting did not take the latest draft; the store keeps it')
  }
  await deps.controller.call('site.draft.handoff', {
    step: 'release',
    generation: begun.generation,
    sha256: d.sha256,
  })
}

/** A value's JSON with every object's keys sorted: equal values, equal text. */
export function canonical(value: unknown): string {
  const walk = (v: unknown): unknown => {
    if (Array.isArray(v)) return v.map(walk)
    if (v !== null && typeof v === 'object') {
      return Object.fromEntries(
        Object.keys(v as Record<string, unknown>)
          .sort()
          .map((k) => [k, walk((v as Record<string, unknown>)[k])]),
      )
    }
    return v
  }
  return JSON.stringify(walk(value) ?? null)
}

/**
 * The draft's store, after whatever handoff the host's choice requires.
 * `actor` names who caused the move, for the store's record.
 */
export async function draftStore(deps: Deps, actor = 'app'): Promise<DraftStore> {
  const wanted = await wantedOwner(deps)
  if (wanted === 'store') {
    await serial(() => moveIn(deps, actor))
    return controllerStore(deps)
  }
  // `settings`: a marker means the store still holds the draft.
  const raw = await deps.store.read(KEY, anything)
  if (isMarker(raw)) await serial(() => moveOut(deps))
  return settingsStore(deps)
}

/** For a site document guard: the marker is never a draft. */
export function isDraftMarker(v: unknown): boolean {
  return isMarker(v)
}
