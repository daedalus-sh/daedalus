import { describe, expect, it } from 'vitest'
import type { LitellmRoute, ProviderModel } from '../lib/providers/kinds'
import type { ProviderReport } from './controller/generated'
import {
  type GatewayClient,
  type GatewayModel,
  gatewayModelsOf,
  planRoutes,
  reconcile,
  syncInventory,
} from './gateway-sync'
import type { FleetProvider } from './providers/fleet'
import { NO_DETAIL, nodeReading, type ProviderReading } from './providers/read'

const pc: FleetProvider = {
  machine: 'pc',
  machineName: 'gaming-pc',
  os: 'windows',
  kind: 'lemonade',
  base: 'http://gaming-pc.lan:13305',
  offered: true,
  ui: null,
}

const model = (id: string, over: Partial<ProviderModel> = {}): ProviderModel => ({
  id,
  labels: [],
  mode: 'chat',
  supportsTools: false,
  supportsVision: false,
  downloaded: true,
  sizeGb: null,
  recipe: null,
  ...over,
})

/** A catalog entry as a machine's agent writes it. */
const wireModel = (id: string): NonNullable<ProviderReport['models']>[number] => ({
  id,
  labels: [],
  downloaded: true,
  size_gb: null,
  recipe: null,
})

/** A report's install, power and lifecycle fields, as an agent with nothing to say writes them. */
const LIFECYCLE_NONE = {
  install: null,
  pid: null,
  session: null,
  owner: null,
  no_user_session: false,
  startup: null,
  wanted: null,
  manual_off: false,
  lifecycle: null,
} satisfies Partial<ProviderReport>

const reading = (
  models: ProviderModel[],
  reachable = true,
  loaded: ProviderReading['health']['loaded'] = [],
): ProviderReading => ({
  kind: 'lemonade',
  base: pc.base,
  reachable,
  reported: true,
  presence: { running: reachable, version: '10.8.1' },
  managed: null,
  health: { ok: reachable, version: '10.8.1', loaded },
  models,
  detail: NO_DETAIL,
  error: null,
  readAt: 0,
  actions: [],
})

/** A gateway in memory: what /model/info would answer, and what was done to it. */
function fakeGateway(rows: GatewayModel[]): GatewayClient & { log: string[] } {
  const log: string[] = []
  let n = 0
  // As LiteLLM answers /model/info: the zero costs left out, and token
  // limits from its own catalog added (1.108–1.109), so the reconcile cannot
  // lean on reading back what it wrote.
  const fromRoute = (id: string, r: LitellmRoute): GatewayModel => {
    const { input_cost_per_token: _i, output_cost_per_token: _o, ...info } = r.model_info
    return {
      id,
      dbModel: true,
      modelName: r.model_name,
      upstream: r.litellm_params.model,
      apiBase: r.litellm_params.api_base,
      timeout: r.litellm_params.timeout ?? null,
      modelInfo: { max_input_tokens: 4096, max_output_tokens: 4096, ...info, id, db_model: true },
      tag: { ...r.model_info.daedalus, rev: r.model_info.daedalus.rev ?? null },
    }
  }
  return {
    log,
    info: async () => rows,
    add: async (r) => {
      rows.push(fromRoute(`db${String(++n)}`, r))
      log.push(`add ${r.model_name}`)
    },
    remove: async (id) => {
      const i = rows.findIndex((x) => x.id === id)
      log.push(`remove ${rows[i]?.modelName ?? id}`)
      if (i >= 0) rows.splice(i, 1)
    },
  }
}

const configRoute = (name: string, upstream: string): GatewayModel => ({
  id: `cfg-${name}`,
  dbModel: false,
  modelName: name,
  upstream,
  apiBase: 'http://gaming-pc.lan:13305/api/v1',
  timeout: 600,
  modelInfo: { id: `cfg-${name}`, db_model: false, mode: 'chat' },
  tag: null,
})

describe('what /model/info says', () => {
  it('keeps the id, the tag and what the reconcile compares', () => {
    const m = gatewayModelsOf({
      data: [
        {
          model_name: 'gemma',
          litellm_params: {
            model: 'openai/G',
            api_base: 'http://x/api/v1',
            timeout: 600,
            api_key: '***',
          },
          model_info: {
            id: 'abc',
            db_model: true,
            mode: 'chat',
            daedalus: { node: 'pc', kind: 'lemonade', id: 'G' },
          },
        },
        { model_name: 'bad' },
      ],
    })
    expect(m).toHaveLength(1)
    expect(m[0]).toMatchObject({
      id: 'abc',
      dbModel: true,
      upstream: 'openai/G',
      timeout: 600,
      tag: { node: 'pc', kind: 'lemonade', id: 'G', rev: null },
    })
  })
})

describe('the plan', () => {
  it('offers every downloaded model under its alias, and refuses a clash', () => {
    const { desired, skipped } = planRoutes({
      readings: [
        {
          provider: pc,
          reading: reading([model('A-GGUF'), model('B', { downloaded: false }), model('C')]),
        },
      ],
      policies: () => ({ C: { alias: 'a' } }),
      existing: [],
    })
    // The plain name was chosen for C; A-GGUF, unnamed, falls back to its id.
    expect(desired.map((d) => d.route.model_name).sort()).toEqual(['a', 'a-gguf'])
    expect(skipped).toEqual([])
    // Two chosen aliases that coincide: neither wins by list order.
    const clash = planRoutes({
      readings: [{ provider: pc, reading: reading([model('A'), model('B')]) }],
      policies: () => ({ A: { alias: 'x' }, B: { alias: 'x' } }),
      existing: [],
    })
    expect(clash.desired).toEqual([])
    expect(clash.skipped).toEqual([{ alias: 'x', why: 'multiple offers, select a unique alias' }])
  })

  it('requires an unambiguous owner even when the incumbent sleeps', async () => {
    const other = { ...pc, machine: 'mac', machineName: 'mac', base: 'http://mac.invalid:13305' }
    const first = { provider: pc, reading: reading([model('G')]) }
    const second = { provider: other, reading: reading([model('G')]) }
    const policy = () => undefined
    for (const readings of [
      [first, second],
      [second, first],
    ]) {
      const gw = fakeGateway([])
      const conflict = await reconcile(gw, readings, policy, 1)
      expect(conflict.skipped.map((s) => s.alias)).toEqual(['g'])
      expect(gw.log).toEqual([])
      await reconcile(gw, [first], policy, 2)
      gw.log.length = 0
      await reconcile(gw, readings, policy, 3)
      await reconcile(gw, [second, { ...first, reading: reading([], false) }], policy, 4)
      expect(gw.log).toEqual([])
      expect((await gw.info()).map((m) => m.tag?.node)).toEqual(['pc'])
      await reconcile(
        gw,
        [second, { ...first, reading: reading([], false) }],
        (p) => (p.machine === 'pc' ? { G: { offer: false } } : undefined),
        5,
      )
      expect(gw.log).toEqual(['remove g'])
    }
    const gw = fakeGateway([configRoute('g', 'openai/G')])
    await reconcile(gw, [second], policy, 1)
    expect(gw.log).toEqual([])
  })

  it('lets a config route to the same upstream be migrated, and blocks a different one', () => {
    const { desired, skipped } = planRoutes({
      readings: [{ provider: pc, reading: reading([model('G'), model('Z')]) }],
      policies: () => ({ G: { alias: 'gemma' }, Z: { alias: 'gpt-image-2' } }),
      existing: [
        configRoute('gemma', 'openai/G'),
        configRoute('gpt-image-2', 'openai/gpt-image-2'),
      ],
    })
    expect(desired.map((d) => d.route.model_name)).toEqual(['gemma'])
    expect(skipped[0]?.why).toMatch(/config\.yaml route to openai\/gpt-image-2/)
  })

  it('takes the context from the loaded model, else from the route it already has', () => {
    const existing: GatewayModel = {
      id: 'db1',
      dbModel: true,
      modelName: 'g',
      upstream: 'openai/G',
      apiBase: 'http://gaming-pc.lan:13305/api/v1',
      timeout: 600,
      modelInfo: { max_input_tokens: 100_000, max_output_tokens: 16_384 },
      tag: { node: 'pc', kind: 'lemonade', id: 'G', rev: null },
    }
    const loaded = planRoutes({
      readings: [
        {
          provider: pc,
          reading: reading([model('G')], true, [
            { id: 'G', device: 'gpu', maxContext: 262144, pinned: false },
          ]),
        },
      ],
      policies: () => ({ G: { alias: 'g' } }),
      existing: [existing],
    })
    expect(loaded.desired[0]?.route.model_info.max_input_tokens).toBe(262144 - 16384)
    const unloaded = planRoutes({
      readings: [{ provider: pc, reading: reading([model('G')]) }],
      policies: () => ({ G: { alias: 'g' } }),
      existing: [existing],
    })
    expect(unloaded.desired[0]?.route.model_info.max_input_tokens).toBe(100_000)
  })
})

describe('the reconcile', () => {
  it('creates, keeps, updates and deletes only what it made', async () => {
    const gw = fakeGateway([configRoute('gemma', 'openai/G')])
    const first = await reconcile(
      gw,
      [
        {
          provider: pc,
          reading: reading([model('G'), model('K', { labels: ['tts'], mode: 'audio_speech' })]),
        },
      ],
      () => ({ G: { alias: 'gemma' } }),
      1,
    )
    expect(first.created.sort()).toEqual(['gemma', 'k'])
    expect(gw.log).toEqual(['add gemma', 'add k'])

    // Nothing changed: everything kept, nothing written.
    gw.log.length = 0
    const second = await reconcile(
      gw,
      [
        {
          provider: pc,
          reading: reading([model('G'), model('K', { labels: ['tts'], mode: 'audio_speech' })]),
        },
      ],
      () => ({ G: { alias: 'gemma' } }),
      2,
    )
    expect(second).toMatchObject({ created: [], updated: [], deleted: [] })
    expect(second.kept.sort()).toEqual(['gemma', 'k'])
    expect(gw.log).toEqual([])

    // A rename is reported as an update; a model gone from a provider that
    // answered is a delete.
    const third = await reconcile(
      gw,
      [{ provider: pc, reading: reading([model('G')]) }],
      () => ({ G: { alias: 'gemma-4' } }),
      3,
    )
    expect(third.updated).toEqual(['gemma-4'])
    expect(third.deleted).toEqual(['k'])
    // A rename is an add, verification and removal (LiteLLM's update keeps the name).
    expect(gw.log.filter((l) => l.startsWith('remove gemma') || l === 'add gemma-4')).toEqual([
      'add gemma-4',
      'remove gemma',
    ])
    // The config route was never touched.
    expect(gw.log.some((l) => l.includes('cfg'))).toBe(false)
  })

  it('keeps the old route after failed creation and settles a lost reply without replay', async () => {
    const gw = fakeGateway([])
    const devices = [{ provider: pc, reading: reading([model('G')]) }]
    await reconcile(gw, devices, () => undefined, 1)
    const rename = () => ({ G: { alias: 'new-name' } })
    const add = gw.add
    gw.add = async () => {
      throw new Error('refused')
    }
    await expect(reconcile(gw, devices, rename, 2)).rejects.toThrow('refused')
    expect((await gw.info()).map((m) => m.modelName)).toEqual(['g'])
    gw.add = async (route) => {
      await add(route)
      throw new Error('reply lost')
    }
    await expect(reconcile(gw, devices, rename, 3)).rejects.toThrow('reply lost')
    expect(gw.log).toEqual(['add g', 'add new-name'])
    await reconcile(gw, devices, rename, 4)
    expect(gw.log).toEqual(['add g', 'add new-name', 'remove g'])
    expect((await gw.info()).map((m) => m.modelName)).toEqual(['new-name'])
  })

  it('does not remove an old route without positive readback', async () => {
    const gw = fakeGateway([])
    const devices = [{ provider: pc, reading: reading([model('G')]) }]
    await reconcile(gw, devices, () => undefined, 1)
    gw.add = async () => {}
    await expect(reconcile(gw, devices, () => ({ G: { alias: 'changed' } }), 2)).rejects.toThrow(
      'did not confirm',
    )
    const [row] = await gw.info()
    if (!row) throw new Error('missing old route')
    row.dbModel = false
    await expect(reconcile(gw, [], () => undefined, 3)).rejects.toThrow('static route')
    expect(gw.log).toEqual(['add g'])
  })

  it('remakes a route whose mode changed, since the LiteLLM update would not carry it', async () => {
    const gw = fakeGateway([])
    const decider = (mode: ProviderModel['mode']) =>
      model('vllm-d3-nano', { labels: ['classification', 'systemone'], mode })
    await reconcile(gw, [{ provider: pc, reading: reading([decider('chat')]) }], () => undefined, 1)
    gw.log.length = 0
    const fixed = await reconcile(
      gw,
      [{ provider: pc, reading: reading([decider('decisions')]) }],
      () => undefined,
      2,
    )
    expect(fixed.updated).toEqual(['vllm-d3-nano'])
    expect(gw.log).toEqual(['add vllm-d3-nano', 'remove vllm-d3-nano'])
    const [row] = await gw.info()
    expect(row?.modelInfo.mode).toBe('decisions')
    expect(row?.upstream).toBe('hosted_vllm/vllm-d3-nano')
  })

  it('remakes a route written before revs once, then leaves it alone', async () => {
    const gw = fakeGateway([])
    await reconcile(gw, [{ provider: pc, reading: reading([model('G')]) }], () => undefined, 1)
    const [row] = await gw.info()
    if (row?.tag == null) throw new Error('no route')
    row.tag = { ...row.tag, rev: null }
    gw.log.length = 0
    const once = await reconcile(
      gw,
      [{ provider: pc, reading: reading([model('G')]) }],
      () => undefined,
      2,
    )
    expect(once.updated).toEqual(['g'])
    expect(gw.log).toEqual(['add g', 'remove g'])
    gw.log.length = 0
    await reconcile(gw, [{ provider: pc, reading: reading([model('G')]) }], () => undefined, 3)
    expect(gw.log).toEqual([])
  })

  it('keeps the routes of a provider that did not answer, and drops a switched-off one', async () => {
    const gw = fakeGateway([])
    await reconcile(gw, [{ provider: pc, reading: reading([model('G')]) }], () => undefined, 1)
    const asleep = await reconcile(
      gw,
      [{ provider: pc, reading: reading([], false) }],
      () => undefined,
      2,
    )
    expect(asleep.kept).toEqual(['g'])
    expect(asleep.deleted).toEqual([])
    const off = await reconcile(
      gw,
      [{ provider: { ...pc, offered: false }, reading: reading([model('G')]) }],
      () => undefined,
      3,
    )
    expect(off.deleted).toEqual(['g'])
  })

  it('drops routes of a machine the box no longer knows', async () => {
    const gw = fakeGateway([])
    await reconcile(gw, [{ provider: pc, reading: reading([model('G')]) }], () => undefined, 1)
    const gone = await reconcile(gw, [], () => undefined, 2)
    expect(gone.deleted).toEqual(['g'])
  })
})

describe('two models with one plain name', () => {
  it('gives the chosen one the name and the other its id', () => {
    const { desired, skipped } = planRoutes({
      readings: [
        {
          provider: pc,
          reading: reading([model('Gemma-4-12B-it-GGUF'), model('Gemma-4-12B-it-MTP-GGUF')]),
        },
      ],
      policies: () => ({ 'Gemma-4-12B-it-MTP-GGUF': { alias: 'gemma-4-12b' } }),
      existing: [],
    })
    expect(desired.map((d) => d.route.model_name).sort()).toEqual([
      'gemma-4-12b',
      'gemma-4-12b-it-gguf',
    ])
    expect(skipped).toEqual([])
  })
})

describe('a node its agent has not reported for', () => {
  const offered = [{ id: 'r1', tag: { node: 'pc', kind: 'lemonade', id: 'G', rev: null } }]
  const held = (): GatewayModel[] =>
    offered.map((o) => ({
      id: o.id,
      dbModel: true,
      modelName: 'g',
      upstream: 'openai/G',
      apiBase: 'http://gaming-pc.lan:13305/api/v1',
      timeout: 600,
      modelInfo: { id: o.id, db_model: true, mode: 'chat', daedalus: o.tag },
      tag: o.tag,
    }))

  it('keeps every route while the machine has sent no document', async () => {
    const gw = fakeGateway(held())
    const none = nodeReading('lemonade', pc.base, {
      id: 'pc',
      connected: true,
      providers: null,
      received_at: null,
    })
    expect(none).toMatchObject({ reachable: false, reported: false })
    const s = await reconcile(gw, [{ provider: pc, reading: none }], () => undefined, 1)
    expect(s.deleted).toEqual([])
    expect(s.kept).toEqual(['g'])
    expect(gw.log).toEqual([])
  })

  it('keeps every route while the controller cannot be asked, or the machine is away', async () => {
    const gw = fakeGateway(held())
    const down = nodeReading('lemonade', pc.base, new Error('connect ENOENT'))
    const away = nodeReading('lemonade', pc.base, {
      id: 'pc',
      connected: false,
      received_at: '2026-09-28T10:00:00Z',
      providers: [
        {
          kind: 'lemonade',
          port: 13305,
          version: '10.8.1',
          running: true,
          healthy: true,
          loaded: [],
          models: [wireModel('G')],
          downloads: [],
          backends: [],
          figures: [],
          read_at: '2026-09-28T10:00:00Z',
          error: null,
          actions: [],
          ...LIFECYCLE_NONE,
        },
      ],
    })
    expect(away).toMatchObject({ reachable: false, reported: true })
    expect(away.models.map((m) => m.id)).toEqual(['G'])
    for (const r of [down, away]) {
      const s = await reconcile(gw, [{ provider: pc, reading: r }], () => undefined, 1)
      expect(s.deleted).toEqual([])
    }
    expect(gw.log).toEqual([])
  })

  it('keeps every route while a running provider has an unreadable catalog', async () => {
    const gw = fakeGateway(held())
    const unknown = nodeReading(
      'lemonade',
      pc.base,
      {
        id: 'pc',
        connected: true,
        received_at: '2026-09-28T10:00:31Z',
        providers: [
          {
            kind: 'lemonade',
            port: 13305,
            version: '2026.40.0',
            running: true,
            healthy: true,
            loaded: [],
            models: null,
            downloads: [],
            backends: [],
            figures: [],
            read_at: '2026-09-28T10:00:30Z',
            error: 'did not answer /api/v1/models',
            actions: [],
            ...LIFECYCLE_NONE,
          },
        ],
      },
      Date.parse('2026-09-28T10:01:00Z'),
    )
    expect(unknown).toMatchObject({ reachable: false, reported: true })
    const s = await reconcile(gw, [{ provider: pc, reading: unknown }], () => undefined, 1)
    expect(s.deleted).toEqual([])
    expect(gw.log).toEqual([])
  })

  it('reads a connected, fresh report as the provider answering', () => {
    const now = Date.parse('2026-09-28T10:01:00Z')
    const report: ProviderReport = {
      kind: 'lemonade',
      port: 13305,
      version: '10.8.1',
      running: true,
      healthy: false,
      loaded: [{ id: 'G', device: 'gpu', max_context: 65536, pinned: false }],
      models: [wireModel('G')],
      downloads: [{ model: 'K', percent: 12, status: 'downloading' }],
      backends: [],
      figures: [],
      read_at: '2026-09-28T10:00:30Z',
      error: 'did not answer /metrics',
      actions: [],
      ...LIFECYCLE_NONE,
    }
    const r = nodeReading(
      'lemonade',
      pc.base,
      { id: 'pc', connected: true, received_at: '2026-09-28T10:00:31Z', providers: [report] },
      now,
    )
    expect(r).toMatchObject({
      reachable: true,
      health: { ok: false, version: '10.8.1' },
      error: 'did not answer /metrics',
    })
    expect(r.detail.downloads).toHaveLength(1)
    // Ten minutes without a report from a connected machine: a stopped reader.
    const stale = nodeReading(
      'lemonade',
      pc.base,
      { id: 'pc', connected: true, received_at: '2026-09-28T10:00:31Z', providers: [report] },
      now + 10 * 60_000,
    )
    expect(stale.reachable).toBe(false)
    expect(stale.error).toMatch(/not reported for 10 minutes/)
  })
})

describe('gateway inventory before writes', () => {
  const external = (name: string) => ({
    model_name: name,
    model_info: { id: 'shared', db_model: true },
  })
  const managed = {
    model_name: 'mine',
    model_info: {
      id: 'shared',
      db_model: true,
      daedalus: { node: 'pc', kind: 'lemonade', id: 'm' },
    },
  }

  it('keeps every external alias even when their deployment IDs coincide', async () => {
    const data = Array.from({ length: 103 }, (_, i) => external(String(i)))
    const inventory = syncInventory({ data })
    expect(inventory.map((row) => row.modelName)).toEqual(data.map((row) => row.model_name))
    const gw = {
      info: async () => inventory,
      add: async () => {
        throw new Error('unexpected add')
      },
      remove: async () => {
        throw new Error('unexpected remove')
      },
    }
    const summary = await reconcile(gw, [], () => undefined, 0)
    expect(summary.deleted).toEqual([])
  })

  it('refuses shared managed IDs in either order, malformed tags and incomplete rows', () => {
    for (const data of [
      [managed, external('other')],
      [external('other'), managed],
      [managed, { ...managed, model_name: 'another' }],
      [external('same'), external('same')],
      [{ ...managed, model_info: { id: 'id', daedalus: {} } }],
      [external('ok'), {}],
      [external(' ')],
      [{ ...managed, model_info: { id: '' } }],
    ]) {
      expect(() => syncInventory({ data })).toThrow('incomplete route inventory')
    }
  })
})
