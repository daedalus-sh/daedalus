import type { Ctx } from '../ctx'

// The site draft's one interface (Daedalus 1.0 wave 6.5.3).
//
// Every reader and writer of the draft goes through `draftStore`: the
// settings forms (core/site/index.ts) and the edits built on them (the
// network edits, core/site/network-edit.ts). The draft lives in the
// controller's store, behind `site.draft.*` (agent store crate `draft`); the
// app's `site.draft` setting and the handoff between the two went in 6.5.6.
//
// A read returns the stored value and a revision (the store's counter); a
// write names the revision it was read at and is refused (false) when another
// write landed in between, so a second tab, an MCP discard or a phone edit
// never silently drops the first.
//
// Never logged: the document. Only revisions and digests.

export type StoredDraft = {
  /** Opaque: hand it back to `write`. */
  revision: string
  /** The stored value, undecoded; null when there is none. */
  value: unknown
}

export type DraftStore = {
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

/** The JSON text a value is stored as. */
function text(value: unknown): string | null {
  return value === undefined || value === null ? null : JSON.stringify(value)
}

/** The draft's store. */
export async function draftStore(deps: Pick<Ctx, 'controller'>): Promise<DraftStore> {
  return {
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
