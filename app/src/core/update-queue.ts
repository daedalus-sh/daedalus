import { SETTING_KEYS } from '../lib/repo/settings'
import { isQueue, type QueueItem, withItem, withoutItem } from '../lib/update-queue'
import type { Ctx } from './ctx'

// The update queue's one interface. The server functions and the MCP tools
// both come through here, so a pin queued from either is on the other's list.
//
// Where it lives is the host's choice (/export/updates.json,
// `fleet.daedalus.updatesQueue`, Daedalus 1.0 wave 6.7.3):
//
//   settings  the `updates.queue` row in the app's Postgres, as before;
//   store     the controller's store, behind `updates.queue.*` (agent store
//             crate `ownership::updates`), which also admits every update
//             run: one scheduler for every door.
//
// **The handoff** follows the site draft's (core/site/draft-store.ts). When
// the host asks for `store` and the setting still holds a queue, the first
// access moves it: `begin_store` pauses the family, `import` lands the
// queue, `transfer` hands the family to the controller once the store holds
// exactly what the setting holds (read again), and only then is the setting
// replaced by a marker that names the store. The way back: `begin_legacy`
// pauses the controller's writes (it refuses while a run is still in
// flight), `handback` gives the latest queue, `release` returns the family
// to the app once it shows it holds that queue, and then the setting gets
// it. A crash between any two steps is finished by the next access: the
// marker stays until the setting holds the queue again. A box that never
// used the store never holds a marker, so the `settings` path makes no
// controller call at all.

const KEY = SETTING_KEYS.updateQueue

/** What the setting holds while the store owns the queue. Not a queue. */
type Marker = { daedalusQueue: 'store'; generation: number }

const isMarker = (v: unknown): v is Marker =>
  typeof v === 'object' &&
  v !== null &&
  (v as Record<string, unknown>).daedalusQueue === 'store' &&
  Number.isSafeInteger((v as Record<string, unknown>).generation) &&
  (v as Marker).generation > 0

const anything = (_: unknown): _ is unknown => true

/** The queue is between owners, or the controller's copy cannot be used. */
export class QueueMoving extends Error {
  constructor(why: string) {
    super(
      `The update queue is moving between the app and the controller (${why}); try again in a moment.`,
    )
    this.name = 'QueueMoving'
  }
}

type Deps = Pick<Ctx, 'store'> &
  Partial<Pick<Ctx, 'controller'>> & {
    /** Where the host wants the queue. Read from /export/updates.json when absent. */
    wanted?: () => Promise<'settings' | 'store'>
  }

async function wantedOwner(deps: Deps): Promise<'settings' | 'store'> {
  if (deps.wanted) return deps.wanted()
  const { updatesExport } = await import('../host/contract/domains/updates')
  return (await updatesExport()).queue
}

function controllerOf(deps: Deps): Ctx['controller'] {
  if (deps.controller === undefined) throw new QueueMoving('no controller here')
  return deps.controller
}

function parseQueue(text: string | null): QueueItem[] {
  if (text === null) throw new QueueMoving('missing controller queue')
  let v: unknown
  try {
    v = JSON.parse(text)
  } catch {
    throw new QueueMoving('invalid controller queue')
  }
  if (!isQueue(v)) throw new QueueMoving('the store holds a queue this app cannot read')
  return v
}

/** Only an absent row means empty. Never overwrite an unknown format. */
async function settingQueue(deps: Deps): Promise<QueueItem[]> {
  const value = await deps.store.read(KEY, anything)
  if (value === undefined) return []
  if (!isQueue(value)) throw new QueueMoving('invalid queue setting')
  return value
}

async function saveSetting(deps: Deps, queue: QueueItem[]): Promise<QueueItem[]> {
  if (queue.length === 0) await deps.store.delete(KEY)
  else await deps.store.write(KEY, queue)
  return queue
}

/** One handoff at a time in this process. */
const SLOT = Symbol.for('daedalus.update-queue.handoff')
function serial<T>(work: () => Promise<T>): Promise<T> {
  const g = globalThis as unknown as Record<symbol, Promise<unknown> | undefined>
  const tail = (g[SLOT] ?? Promise.resolve()).catch(() => undefined).then(work)
  g[SLOT] = tail
  return tail
}

/** Move the setting's queue into the store; returns once the store owns it. */
async function moveIn(deps: Deps, actor: string): Promise<void> {
  const controller = controllerOf(deps)
  const marker = await deps.store.read(KEY, anything)
  if (isMarker(marker)) {
    const q = await controller.call('updates.queue.read')
    if (q.owner === 'rust' && q.generation !== marker.generation)
      throw new QueueMoving('controller generation differs from the marker')
    if (q.owner === 'rust' && !q.paused) return
    // A way back that stopped part-way: finish it, then come in again.
    await moveOut(deps)
  }
  const queue = await settingQueue(deps)
  const begun = await controller.call('updates.handoff', { step: 'begin_store' })
  if (begun.owner === 'legacy' && begun.paused) {
    await controller.call('updates.handoff', {
      step: 'import',
      generation: begun.generation,
      queue: JSON.stringify(queue),
      actor,
    })
    // Read again: the store takes the family only if it holds what the
    // setting holds now.
    await controller.call('updates.handoff', {
      step: 'transfer',
      generation: begun.generation,
      queue: JSON.stringify(await settingQueue(deps)),
    })
  } else if (begun.owner === 'rust') {
    // A transfer that landed before a crash: finish it (a repeat is a no-op).
    await controller.call('updates.handoff', { step: 'transfer', queue: JSON.stringify(queue) })
  } else {
    throw new QueueMoving(`the store answered ${begun.owner}`)
  }
  const now = await controller.call('updates.queue.read')
  if (now.owner !== 'rust' || now.paused) throw new QueueMoving(`the store is ${now.owner}`)
  parseQueue(now.queue)
  await deps.store.write(KEY, {
    daedalusQueue: 'store',
    generation: now.generation,
  } satisfies Marker)
}

/** The way back: the store's latest queue to the app, then into the setting. */
async function moveOut(deps: Deps): Promise<void> {
  const marker = await deps.store.read(KEY, anything)
  if (!isMarker(marker)) return
  const controller = controllerOf(deps)
  const held = await controller.call('updates.queue.read')
  const expected = held.owner === 'legacy' ? marker.generation + 1 : marker.generation
  if (held.generation !== expected) throw new QueueMoving('stale queue handback')
  parseQueue(held.queue)
  if (held.owner === 'rust') {
    const begun = await controller.call('updates.handoff', { step: 'begin_legacy' })
    if (begun.owner !== 'rust' || !begun.paused || begun.generation !== marker.generation)
      throw new QueueMoving(`the store answered ${begun.owner}`)
    const handed = await controller.call('updates.handoff', {
      step: 'handback',
      generation: begun.generation,
    })
    parseQueue(handed.queue)
    await controller.call('updates.handoff', {
      step: 'release',
      generation: begun.generation,
      queue: handed.queue ?? undefined,
    })
  } else if (held.owner === 'legacy' && held.paused) {
    // A release that stopped between its two halves: finish it.
    await controller.call('updates.handoff', { step: 'release', queue: held.queue ?? undefined })
  } else if (held.owner !== 'legacy') {
    throw new QueueMoving(`the setting names the store, which is ${held.owner}`)
  }
  // The app owns the family again; the store's copy is the latest, and
  // nothing can write it now. Into the setting, which drops the marker.
  const back = await controller.call('updates.queue.read')
  if (back.owner !== 'legacy' || back.paused || back.generation !== marker.generation + 1)
    throw new QueueMoving(`the store is ${back.owner}`)
  await saveSetting(deps, parseQueue(back.queue))
}

type QueueStore = {
  where: 'settings' | 'store'
  read(): Promise<QueueItem[]>
  /** Apply `change` to the queue as it stands, and keep the result. */
  update(change: (queue: QueueItem[]) => QueueItem[], actor: string): Promise<QueueItem[]>
}

function settingsStore(deps: Deps): QueueStore {
  return {
    where: 'settings',
    read: () => settingQueue(deps),
    update: (change) => serial(async () => saveSetting(deps, change(await settingQueue(deps)))),
  }
}

function controllerStore(deps: Deps): QueueStore {
  const controller = controllerOf(deps)
  const read = async () => {
    const q = await controller.call('updates.queue.read')
    if (q.owner !== 'rust' || q.paused) throw new QueueMoving(`the store is ${q.owner}`)
    return { revision: q.revision ?? 0, queue: parseQueue(q.queue) }
  }
  return {
    where: 'store',
    read: async () => (await read()).queue,
    async update(change, actor) {
      // Another door's write in between is a conflict: read again and
      // re-apply, so neither change is dropped.
      for (let attempt = 0; attempt < 5; attempt++) {
        const now = await read()
        const next = change(now.queue)
        const r = await controller.call('updates.queue.write', {
          expected: now.revision,
          queue: JSON.stringify(next),
          actor,
        })
        if (r.outcome === 'written') return next
        if (r.outcome === 'not_owner') throw new QueueMoving('the store gave the queue up')
      }
      throw new QueueMoving('the queue kept changing under this write')
    },
  }
}

/** The queue's store, after whatever handoff the host's choice requires. */
export async function queueStore(deps: Deps, actor = 'app'): Promise<QueueStore> {
  if ((await wantedOwner(deps)) === 'store') {
    await serial(() => moveIn(deps, actor))
    return controllerStore(deps)
  }
  // `settings`: a marker means the store still holds the queue.
  if (isMarker(await deps.store.read(KEY, anything))) await serial(() => moveOut(deps))
  return settingsStore(deps)
}

export const readQueue = async (ctx: Deps): Promise<QueueItem[]> => (await queueStore(ctx)).read()

export const queueItem = async (ctx: Deps, item: QueueItem): Promise<QueueItem[]> =>
  (await queueStore(ctx)).update((q) => withItem(q, item), 'app')

export const unqueueItem = async (ctx: Deps, container: string): Promise<QueueItem[]> =>
  (await queueStore(ctx)).update((q) => withoutItem(q, container), 'app')

export const clearQueue = async (ctx: Deps): Promise<QueueItem[]> =>
  (await queueStore(ctx)).update(() => [], 'app')

/** Compare all reviewed fields, independent of JSON object key order. */
function sameItem(a: QueueItem, b: QueueItem): boolean {
  return (
    a.container === b.container &&
    a.toTag === b.toTag &&
    a.tag === b.tag &&
    a.ceremony === b.ceremony &&
    a.typed === b.typed &&
    a.lockstep.length === b.lockstep.length &&
    a.lockstep.every((name, i) => name === b.lockstep[i])
  )
}

export function sameBatch(actual: QueueItem[], reviewed: QueueItem[]): boolean {
  return (
    actual.length === reviewed.length &&
    actual.every((item, i) => {
      const other = reviewed[i]
      return other !== undefined && sameItem(item, other)
    })
  )
}

/** Only the legacy owner needs the browser to report settlement. Rust
 * reconciles the actual run, including if the browser disappears. */
export async function settleBatch(deps: Deps, completed: QueueItem[]): Promise<QueueItem[]> {
  const store = await queueStore(deps)
  if (store.where === 'store') return store.read()
  return store.update(
    (items) => items.filter((item) => !completed.some((done) => sameItem(item, done))),
    'app',
  )
}

/** The lists the store keeps as last computed (store crate `ownership::updates`). */
export type UpdateList = 'updates.pending' | 'versions.pending' | 'images.freshness'

/**
 * With the queue in the store, keep a list as just computed there too, so
 * the controller answers from it once its own updaters read it (6.7.4).
 * Never in the way of the answer: a store that cannot take it says so in
 * the log, and the caller gets its list either way.
 */
export async function keepList<T>(deps: Deps, name: UpdateList, value: T): Promise<T> {
  try {
    if ((await wantedOwner(deps)) !== 'store') return value
    await controllerOf(deps).call('updates.list.write', {
      name,
      body: JSON.stringify(value),
      checked_at: Math.floor(Date.now() / 1000),
    })
  } catch (e) {
    console.error(`[update-queue] ${name} not kept: ${e instanceof Error ? e.message : String(e)}`)
  }
  return value
}

/** The store's update runs, newest last, when it holds the family; else null. */
export async function storeRuns(deps: Deps) {
  if ((await wantedOwner(deps)) !== 'store') return null
  const { runs } = await controllerOf(deps).call('updates.runs', {})
  return runs.slice(-20)
}
