import { describe, expect, it } from 'vitest'
import { DraftMoving, draftStore } from './draft-store'

// The store side is a model of the agent's store crate `draft` (its tests
// are the authority). What is checked here is the app's half: a read hands
// back the store's revision, a write names it, and a store that does not own
// the draft refuses both.

function fakeController() {
  const s = { owner: 'store', revision: 0, document: null as string | null }
  const calls: string[] = []
  const call = async (m: string, p?: Record<string, unknown>) => {
    calls.push(m)
    if (m === 'site.draft.read') return { ...s }
    if (m === 'site.draft.write') {
      if (s.owner !== 'store') return { outcome: 'not_owner', revision: s.revision, owner: s.owner }
      if (p?.expected !== s.revision)
        return { outcome: 'conflict', revision: s.revision, owner: s.owner }
      s.revision += 1
      s.document = (p?.document as string | null) ?? null
      return { outcome: 'written', revision: s.revision, owner: s.owner }
    }
    throw new Error(`unexpected ${m}`)
  }
  return { state: s, calls, deps: { controller: { call } as never } }
}

const A = { identity: { timezone: 'UTC', baseDomain: 'a.example' }, modules: { enabled: {} } }
const B = { identity: { timezone: 'UTC', baseDomain: 'b.example' }, modules: { enabled: {} } }

describe('the site draft in the controller store', () => {
  it('reads and writes there, and refuses a stale write', async () => {
    const c = fakeController()
    const d = await draftStore(c.deps)
    const r = await d.read()
    expect(r.value).toBeNull()
    expect(await d.write(r.revision, A, 'tab1')).toBe(true)
    expect(await d.write(r.revision, B, 'tab2')).toBe(false)
    expect((await d.read()).value).toEqual(A)
    // Dropping it is a write of null.
    const now = await d.read()
    expect(await d.write(now.revision, null, 'discard')).toBe(true)
    expect((await d.read()).value).toBeNull()
    expect(c.calls.every((m) => m === 'site.draft.read' || m === 'site.draft.write')).toBe(true)
  })

  it('refuses a revision it never handed out', async () => {
    const c = fakeController()
    const d = await draftStore(c.deps)
    expect(await d.write('l:absent', A, 'tab')).toBe(false)
    expect(c.calls).toEqual([])
  })

  it('refuses reads and writes while the store does not own the draft', async () => {
    const c = fakeController()
    const d = await draftStore(c.deps)
    const r = await d.read()
    c.state.owner = 'moving-out'
    await expect(d.write(r.revision, A, 'tab')).rejects.toThrow(DraftMoving)
    await expect(d.read()).rejects.toThrow(DraftMoving)
  })
})
