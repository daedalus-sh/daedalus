import { describe, expect, it } from 'vitest'
import { canonical, DraftMoving, digestOf, draftStore } from './draft-store'

// The store side is a model of the agent's store crate `draft` (its tests
// are the authority); the setting is a model of Postgres jsonb, which keeps
// its own key order. What is checked here is the app's half of the protocol:
// which calls each path makes, in what order, and what survives a crash
// between two of them.

type Owner = 'legacy' | 'moving-in' | 'store' | 'moving-out'

function fakeController() {
  const s = {
    owner: 'legacy' as Owner,
    generation: 0,
    revision: 0,
    document: null as string | null,
    imported: null as string | null,
    released: null as string | null,
  }
  const calls: string[] = []
  let failAfter: string | null = null
  const call = async (m: string, p?: Record<string, unknown>) => {
    calls.push(m === 'site.draft.handoff' ? `handoff.${String(p?.step)}` : m)
    const answer = (() => {
      switch (m) {
        case 'site.draft.read':
          return { ...s, sha256: digestOf(s.document) }
        case 'site.draft.write': {
          if (s.owner !== 'store')
            return { outcome: 'not_owner', revision: s.revision, owner: s.owner }
          if (p?.expected !== s.revision)
            return { outcome: 'conflict', revision: s.revision, owner: s.owner }
          s.revision += 1
          s.document = (p?.document as string | null) ?? null
          return { outcome: 'written', revision: s.revision, owner: s.owner }
        }
        case 'site.draft.handoff': {
          const step = p?.step
          if (step === 'begin_store') {
            if (s.owner === 'store' || s.owner === 'moving-in') break
            s.owner = 'moving-in'
            s.generation += 1
            s.revision += 1
            s.document = null
          } else if (step === 'begin_legacy') {
            if (s.owner === 'legacy' || s.owner === 'moving-out') break
            s.owner = s.owner === 'moving-in' ? 'legacy' : 'moving-out'
            s.generation += 1
            s.revision += 1
          } else if (step === 'import') {
            if (s.owner !== 'moving-in' || p?.generation !== s.generation)
              throw new Error('stale handoff')
            const doc = (p?.document as string | undefined) ?? null
            if (digestOf(doc) !== p?.sha256) throw new Error('the draft is not its digest')
            s.owner = 'store'
            s.revision += 1
            s.document = doc
            s.imported = p.sha256 as string
          } else if (step === 'release') {
            if (s.owner !== 'moving-out' || p?.generation !== s.generation)
              throw new Error('stale way back')
            if (digestOf(s.document) !== p?.sha256) throw new Error('not the latest draft')
            s.owner = 'legacy'
            s.generation += 1
            s.revision += 1
            s.document = null
            s.released = p.sha256 as string
          }
          break
        }
        default:
          throw new Error(`unexpected ${m}`)
      }
      return { owner: s.owner, generation: s.generation, revision: s.revision }
    })()
    if (failAfter !== null && calls[calls.length - 1] === failAfter) {
      failAfter = null
      throw new Error('the process stopped here')
    }
    return answer
  }
  return {
    state: s,
    calls,
    crashAfter(step: string) {
      failAfter = step
    },
    controller: { call } as never,
  }
}

/** Postgres jsonb: what comes back has its keys in another order. */
function fakeSettings() {
  const rows = new Map<string, unknown>()
  const reorder = (v: unknown): unknown => {
    if (Array.isArray(v)) return v.map(reorder)
    if (v !== null && typeof v === 'object') {
      return Object.fromEntries(
        Object.keys(v as Record<string, unknown>)
          .sort()
          .reverse()
          .map((k) => [k, reorder((v as Record<string, unknown>)[k])]),
      )
    }
    return v
  }
  let failWrites = false
  return {
    rows,
    failNextWrite() {
      failWrites = true
    },
    store: {
      async read<T>(key: string, guard: (v: unknown) => v is T) {
        const v = rows.get(key)
        return v !== undefined && guard(v) ? v : undefined
      },
      async write(key: string, value: unknown) {
        if (failWrites) {
          failWrites = false
          throw new Error('the process stopped here')
        }
        rows.set(key, reorder(JSON.parse(JSON.stringify(value))))
      },
      async delete(key: string) {
        rows.delete(key)
      },
    },
  }
}

const A = { identity: { timezone: 'UTC', baseDomain: 'a.example' }, modules: { enabled: {} } }
const B = { identity: { timezone: 'UTC', baseDomain: 'b.example' }, modules: { enabled: {} } }

function deps(
  c: ReturnType<typeof fakeController>,
  st: ReturnType<typeof fakeSettings>,
  wanted: 'settings' | 'store',
) {
  return { controller: c.controller, store: st.store, wanted: async () => wanted }
}

describe('the site draft behind one interface', () => {
  it('stays in the setting with no controller call, and refuses a stale write', async () => {
    const c = fakeController()
    const st = fakeSettings()
    const d = await draftStore(deps(c, st, 'settings'))
    expect(d.where).toBe('settings')
    const first = await d.read()
    expect(first.value).toBeNull()
    expect(await d.write(first.revision, A, 'tab1')).toBe(true)
    // A second tab read before the first wrote: refused, the first kept.
    expect(await d.write(first.revision, B, 'tab2')).toBe(false)
    const now = await d.read()
    expect(canonical(now.value)).toBe(canonical(A))
    // A discard decided on the old read is refused too; on the new one, it drops.
    expect(await d.write(first.revision, null, 'discard')).toBe(false)
    expect(await d.write(now.revision, null, 'discard')).toBe(true)
    expect(st.rows.has('site.draft')).toBe(false)
    expect(c.calls).toEqual([])
  })

  it('moves the draft into the store, then reads and writes it there', async () => {
    const c = fakeController()
    const st = fakeSettings()
    await st.store.write('site.draft', A)
    const d = await draftStore(deps(c, st, 'store'))
    expect(d.where).toBe('store')
    expect(c.calls).toEqual(['handoff.begin_store', 'handoff.import'])
    // The setting now names the store; it is no site document.
    expect((st.rows.get('site.draft') as Record<string, unknown>).daedalusDraft).toBe('store')
    const r = await d.read()
    expect(canonical(r.value)).toBe(canonical(A))
    expect(await d.write(r.revision, B, 'tab1')).toBe(true)
    expect(await d.write(r.revision, A, 'tab2')).toBe(false)
    expect(canonical((await d.read()).value)).toBe(canonical(B))
    // A second access does not move anything again.
    c.calls.length = 0
    await draftStore(deps(c, st, 'store'))
    expect(c.calls).toEqual(['site.draft.read'])
  })

  it('finishes a handoff that stopped between the import and the marker', async () => {
    const c = fakeController()
    const st = fakeSettings()
    await st.store.write('site.draft', A)
    st.failNextWrite()
    await expect(draftStore(deps(c, st, 'store'))).rejects.toThrow('stopped')
    // The store owns it, the setting still holds the draft: the next access
    // sees the store landed exactly this one and only writes the marker.
    expect(c.state.owner).toBe('store')
    const revision = c.state.revision
    await draftStore(deps(c, st, 'store'))
    expect(c.state.revision).toBe(revision)
    expect((st.rows.get('site.draft') as Record<string, unknown>).daedalusDraft).toBe('store')
  })

  it('refuses to replace either side when both hold different drafts', async () => {
    const c = fakeController()
    const st = fakeSettings()
    await st.store.write('site.draft', A)
    st.failNextWrite()
    await expect(draftStore(deps(c, st, 'store'))).rejects.toThrow('stopped')
    // An edit to the setting by an older engine while the marker was missing.
    await st.store.write('site.draft', B)
    await expect(draftStore(deps(c, st, 'store'))).rejects.toThrow(DraftMoving)
    expect(c.state.document).not.toBeNull()
    expect(canonical(st.rows.get('site.draft'))).toBe(canonical(B))
  })

  it('takes the latest revision back on the way back, whatever order jsonb keeps', async () => {
    const c = fakeController()
    const st = fakeSettings()
    await st.store.write('site.draft', A)
    const inStore = await draftStore(deps(c, st, 'store'))
    const r = await inStore.read()
    expect(await inStore.write(r.revision, B, 'tab')).toBe(true)
    c.calls.length = 0
    const back = await draftStore(deps(c, st, 'settings'))
    expect(back.where).toBe('settings')
    expect(c.calls).toEqual(['handoff.begin_legacy', 'site.draft.read', 'handoff.release'])
    expect(c.state.owner).toBe('legacy')
    expect(c.state.document).toBeNull()
    expect(canonical((await back.read()).value)).toBe(canonical(B))
    // Settled: no more controller calls on the settings path.
    c.calls.length = 0
    await draftStore(deps(c, st, 'settings'))
    expect(c.calls).toEqual([])
  })

  it('a way back that stopped before the release leaves the setting holding the draft', async () => {
    const c = fakeController()
    const st = fakeSettings()
    await st.store.write('site.draft', A)
    await draftStore(deps(c, st, 'store'))
    c.crashAfter('site.draft.read')
    await expect(draftStore(deps(c, st, 'settings'))).rejects.toThrow('stopped')
    // The read stopped it before the setting was written: the marker stays,
    // and the next access does the way back again from the same pause.
    expect(c.state.owner).toBe('moving-out')
    await draftStore(deps(c, st, 'settings'))
    expect(c.state.owner).toBe('legacy')
    expect(canonical(st.rows.get('site.draft'))).toBe(canonical(A))
    // Moving in again later starts from what the setting holds.
    await draftStore(deps(c, st, 'store'))
    expect(c.state.owner).toBe('store')
    expect(canonical(JSON.parse(c.state.document as string))).toBe(canonical(A))
  })

  it('refuses writes while the store is moving', async () => {
    const c = fakeController()
    const st = fakeSettings()
    const d = await draftStore(deps(c, st, 'store'))
    const r = await d.read()
    c.state.owner = 'moving-out'
    await expect(d.write(r.revision, A, 'tab')).rejects.toThrow(DraftMoving)
    await expect(d.read()).rejects.toThrow(DraftMoving)
  })
})
