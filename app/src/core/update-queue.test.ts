import { describe, expect, it } from 'vitest'
import type { QueueItem } from '../lib/update-queue'
import {
  clearQueue,
  QueueMoving,
  queueItem,
  queueStore,
  readQueue,
  sameBatch,
  settleBatch,
  unqueueItem,
} from './update-queue'

// The store side is a model of the agent's store crate `ownership::updates`
// and its controller methods (agent/src/controller/api/updates.rs; their
// tests are the authority). What is checked here is the app's half: which
// calls each path makes, in what order, and what survives a crash between
// two of them.

type Exec = 'legacy' | 'rust'

function fakeController() {
  const s = {
    owner: null as { exec: Exec; paused: boolean; generation: number } | null,
    queue: null as string | null,
    revision: 0,
    checkpoint: null as string | null,
    /** Runs admitted and not yet settled: a handoff waits for them. */
    outstanding: 0,
  }
  const norm = (text: string) => JSON.stringify(JSON.parse(text))
  const calls: string[] = []
  let failAfter: string | null = null
  const paused = (exec: Exec, generation: unknown) => {
    if (s.owner?.exec !== exec || !s.owner.paused) throw new Error('not paused for this step')
    if (generation !== s.owner.generation) throw new Error('stale generation')
  }
  const call = async (m: string, p?: Record<string, unknown>) => {
    calls.push(m === 'updates.handoff' ? `handoff.${String(p?.step)}` : m)
    const answer = (() => {
      const o = s.owner
      switch (m) {
        case 'updates.queue.read':
          return {
            owner: o === null ? 'none' : o.exec,
            paused: o?.paused ?? false,
            generation: o?.generation ?? 0,
            revision: s.queue === null ? null : s.revision,
            queue: s.queue,
            sha256: s.queue,
          }
        case 'updates.queue.write':
          if (o?.exec !== 'rust' || o.paused) return { outcome: 'not_owner', revision: null }
          if (p?.expected !== s.revision) return { outcome: 'conflict', revision: s.revision }
          s.revision += 1
          s.queue = norm(p.queue as string)
          return { outcome: 'written', revision: s.revision }
        case 'updates.handoff': {
          let handed: string | null = null
          switch (p?.step) {
            case 'begin_store':
              if (o === null) s.owner = { exec: 'legacy', paused: true, generation: 1 }
              else if (o.exec === 'legacy' && !o.paused) o.paused = true
              break
            case 'import':
              paused('legacy', p.generation)
              if (s.outstanding > 0) throw new Error('runs outstanding')
              s.queue = norm(p.queue as string)
              s.revision += 1
              break
            case 'transfer':
              if (o?.exec === 'rust' && o.paused) {
                if (s.checkpoint !== s.queue) throw new Error('not the checkpoint')
                o.paused = false
              } else if (o?.exec !== 'rust') {
                paused('legacy', p.generation)
                if (norm(p.queue as string) !== s.queue) throw new Error('the replica differs')
                s.checkpoint = s.queue
                s.owner = { exec: 'rust', paused: true, generation: (o?.generation ?? 0) + 1 }
                failIf('transfer.resume')
                s.owner.paused = false
              }
              break
            case 'begin_legacy':
              if (o?.exec === 'rust' && !o.paused) {
                o.paused = true
                s.checkpoint = null
              }
              break
            case 'handback':
              paused('rust', p.generation)
              if (s.outstanding > 0) throw new Error('runs outstanding')
              handed = s.queue ?? '[]'
              break
            case 'release':
              if (o?.exec === 'legacy' && o.paused) {
                if (s.checkpoint !== s.queue) throw new Error('not the checkpoint')
                o.paused = false
              } else if (o?.exec !== 'legacy') {
                paused('rust', p.generation)
                if (norm(p.queue as string) !== (s.queue ?? '[]'))
                  throw new Error('the replica differs')
                s.checkpoint = s.queue
                s.owner = { exec: 'legacy', paused: true, generation: (o?.generation ?? 0) + 1 }
                failIf('release.resume')
                s.owner.paused = false
              }
              break
            default:
              throw new Error('unknown step')
          }
          const now = s.owner
          return {
            owner: now === null ? 'none' : now.exec,
            paused: now?.paused ?? false,
            generation: now?.generation ?? 0,
            queue: handed,
            sha256: handed,
          }
        }
        case 'updates.queue.run':
          if (p?.sha256 !== s.queue) throw new Error('the queue changed since it was read')
          s.outstanding += 1
          return { run: 'r1', verb: 'image-update', outcome: null, detail: '', verbs: null }
        default:
          throw new Error(`unexpected ${m}`)
      }
    })()
    failIf(calls[calls.length - 1] ?? '')
    return answer
  }
  const failIf = (point: string) => {
    if (failAfter !== null && point === failAfter) {
      failAfter = null
      throw new Error('the process stopped here')
    }
  }
  return {
    state: s,
    calls,
    crashAfter(point: string) {
      failAfter = point
    },
    controller: { call } as never,
  }
}

function fakeSettings() {
  const rows = new Map<string, unknown>()
  return {
    rows,
    store: {
      async read<T>(key: string, guard: (v: unknown) => v is T) {
        const v = rows.get(key)
        return v !== undefined && guard(v) ? v : undefined
      },
      async write(key: string, value: unknown) {
        rows.set(key, JSON.parse(JSON.stringify(value)))
      },
      async delete(key: string) {
        rows.delete(key)
      },
    },
  }
}

const item = (container: string): QueueItem => ({
  container,
  toTag: '2.0',
  tag: '1.0',
  lockstep: [],
  ceremony: null,
  typed: '',
})

function deps(
  c: ReturnType<typeof fakeController>,
  st: ReturnType<typeof fakeSettings>,
  wanted: 'settings' | 'store',
) {
  return { controller: c.controller, store: st.store, wanted: async () => wanted }
}

describe('the update queue behind one interface', () => {
  it('stays in the setting, with no controller call, while the host asks for settings', async () => {
    const c = fakeController()
    const st = fakeSettings()
    const d = deps(c, st, 'settings')
    expect(await queueItem(d, item('grafana'))).toEqual([item('grafana')])
    expect(await queueItem(d, item('loki'))).toEqual([item('grafana'), item('loki')])
    expect(await unqueueItem(d, 'grafana')).toEqual([item('loki')])
    expect(await clearQueue(d)).toEqual([])
    expect(st.rows.has('updates.queue')).toBe(false)
    expect(c.calls).toEqual([])
  })

  it('moves the queue into the store, then reads and writes it there', async () => {
    const c = fakeController()
    const st = fakeSettings()
    await queueItem(deps(c, st, 'settings'), item('grafana'))
    const d = deps(c, st, 'store')
    expect(await readQueue(d)).toEqual([item('grafana')])
    expect(c.calls.slice(0, 3)).toEqual([
      'handoff.begin_store',
      'handoff.import',
      'handoff.transfer',
    ])
    expect(st.rows.get('updates.queue')).toEqual({ daedalusQueue: 'store', generation: 2 })
    expect(await queueItem(d, item('loki'))).toEqual([item('grafana'), item('loki')])
    expect(JSON.parse(c.state.queue ?? '[]')).toEqual([item('grafana'), item('loki')])
    // A second access makes no handoff call.
    c.calls.length = 0
    await readQueue(d)
    expect(c.calls).toEqual(['updates.queue.read', 'updates.queue.read'])
  })

  it('re-applies a change over another door’s write instead of dropping either', async () => {
    const c = fakeController()
    const st = fakeSettings()
    const d = deps(c, st, 'store')
    await readQueue(d)
    const store = await queueStore(d)
    let raced = false
    const next = await store.update((q) => {
      if (!raced) {
        raced = true
        // Another door lands a write between this read and this write.
        c.state.queue = JSON.stringify([item('pg')])
        c.state.revision += 1
      }
      return [...q, item('loki')]
    }, 'op')
    expect(next).toEqual([item('pg'), item('loki')])
  })

  it('finishes a transfer that stopped before the marker, and refuses a setting changed mid-move', async () => {
    const c = fakeController()
    const st = fakeSettings()
    await queueItem(deps(c, st, 'settings'), item('grafana'))
    c.crashAfter('transfer.resume')
    await expect(readQueue(deps(c, st, 'store'))).rejects.toThrow('stopped')
    expect(c.state.owner).toEqual({ exec: 'rust', paused: true, generation: 2 })
    expect(await readQueue(deps(c, st, 'store'))).toEqual([item('grafana')])
    expect(c.state.owner?.paused).toBe(false)

    const c2 = fakeController()
    const st2 = fakeSettings()
    await queueItem(deps(c2, st2, 'settings'), item('grafana'))
    // The setting changes after the import: the store does not take it.
    c2.crashAfter('handoff.import')
    await expect(readQueue(deps(c2, st2, 'store'))).rejects.toThrow('stopped')
    await queueItem(deps(c2, st2, 'settings'), item('loki'))
    expect(c2.state.owner?.exec).toBe('legacy')
    // The next access imports the queue as it stands now.
    expect(await readQueue(deps(c2, st2, 'store'))).toEqual([item('grafana'), item('loki')])
  })

  it('takes the latest queue back, after the runs in flight, and survives a stop in between', async () => {
    const c = fakeController()
    const st = fakeSettings()
    const inStore = deps(c, st, 'store')
    await queueItem(inStore, item('grafana'))
    await queueItem(inStore, item('loki'))
    // A run in flight: the way back pauses the store and waits for it.
    c.state.outstanding = 1
    await expect(readQueue(deps(c, st, 'settings'))).rejects.toThrow('runs outstanding')
    expect(c.state.owner).toMatchObject({ exec: 'rust', paused: true })
    await expect(queueItem(inStore, item('pg'))).rejects.toThrow()
    c.state.outstanding = 0
    // The release lands, the process stops before the setting is written:
    // the marker stays, and the next access finishes from the store's copy.
    c.crashAfter('release.resume')
    await expect(readQueue(deps(c, st, 'settings'))).rejects.toThrow('stopped')
    expect(st.rows.get('updates.queue')).toMatchObject({ daedalusQueue: 'store' })
    expect(await readQueue(deps(c, st, 'settings'))).toEqual([item('grafana'), item('loki')])
    expect(st.rows.get('updates.queue')).toEqual([item('grafana'), item('loki')])
    expect(c.state.owner).toMatchObject({ exec: 'legacy', paused: false })
    c.calls.length = 0
    await readQueue(deps(c, st, 'settings'))
    expect(c.calls).toEqual([])
  })

  it('names the move when the store gives the queue up under a write', async () => {
    const c = fakeController()
    const st = fakeSettings()
    const d = deps(c, st, 'store')
    const store = await queueStore(d)
    c.state.owner = { exec: 'rust', paused: true, generation: 2 }
    await expect(store.update(() => [item('pg')], 'op')).rejects.toBeInstanceOf(QueueMoving)
  })

  it('refuses malformed settings before import or overwrite', async () => {
    const c = fakeController()
    const st = fakeSettings()
    for (const bad of [null, [42], { daedalusQueue: 'store', generation: -1 }]) {
      st.rows.set('updates.queue', bad)
      await expect(readQueue(deps(c, st, 'store'))).rejects.toBeInstanceOf(QueueMoving)
      await expect(clearQueue(deps(c, st, 'settings'))).rejects.toBeInstanceOf(QueueMoving)
      expect(st.rows.get('updates.queue')).toBe(bad)
    }
    expect(c.calls).toEqual([])
  })

  it('keeps the marker when the store copy is missing or from another generation', async () => {
    const c = fakeController()
    const st = fakeSettings()
    await queueItem(deps(c, st, 'store'), item('pg'))
    const marker = st.rows.get('updates.queue')
    c.state.owner = { exec: 'rust', generation: 4, paused: false }
    await expect(readQueue(deps(c, st, 'store'))).rejects.toBeInstanceOf(QueueMoving)
    await expect(readQueue(deps(c, st, 'settings'))).rejects.toBeInstanceOf(QueueMoving)
    c.state.owner.generation = 2
    c.state.queue = null
    await expect(readQueue(deps(c, st, 'store'))).rejects.toBeInstanceOf(QueueMoving)
    await expect(readQueue(deps(c, st, 'settings'))).rejects.toBeInstanceOf(QueueMoving)
    expect(st.rows.get('updates.queue')).toBe(marker)
    expect(c.calls).not.toContain('handoff.begin_legacy')
  })

  it('serializes simultaneous settings writes and refuses an old writer after transfer', async () => {
    const c = fakeController()
    const st = fakeSettings()
    const before = deps(c, st, 'settings')
    const stale = await queueStore(before)
    await Promise.all([queueItem(before, item('pg')), queueItem(before, item('loki'))])
    const after = deps(c, st, 'store')
    expect(await readQueue(after)).toEqual([item('pg'), item('loki')])
    await expect(stale.update(() => [], 'app')).rejects.toBeInstanceOf(QueueMoving)
    expect(await readQueue(after)).toEqual([item('pg'), item('loki')])
  })

  it('settles only the reviewed legacy items and leaves Rust settlement to the worker', async () => {
    const c = fakeController()
    const st = fakeSettings()
    const before = deps(c, st, 'settings')
    const batch = [item('pg'), item('loki')]
    const changed = { ...item('pg'), toTag: '3.0' }
    expect(sameBatch(batch, [changed, item('loki')])).toBe(false)
    expect(sameBatch(batch, [item('pg'), { ...item('loki'), lockstep: ['other'] }])).toBe(false)
    expect(sameBatch(batch, [item('pg'), item('loki')])).toBe(true)
    for (const pin of [changed, item('loki'), item('new')]) await queueItem(before, pin)
    expect(await settleBatch(before, batch)).toEqual([changed, item('new')])
    const after = deps(c, st, 'store')
    await readQueue(after)
    c.calls.length = 0
    expect(await settleBatch(after, [changed])).toEqual([changed, item('new')])
    expect(c.calls).not.toContain('updates.queue.write')
  })
})
