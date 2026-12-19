import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { activeModules, type ModuleState } from './active'
import { drawnBy } from './drawn'
import { composeModules, legacyTabs, type ModuleTabs } from './faces'
import type { ModuleManifest, TabSpec } from './manifest'
import { MODULES } from './registry'

// The rail composed from `modules.tabs` must be the rail the UI draws today
// whenever the answer is today's (Node's `legacyTabs`), and must refuse what
// no trusted view draws. The controller's own answer is compared with Node's
// on the box (`both`); here the engine's manifests are checked against the
// views, and — given the host's private modules — against the whole rail.

/** One spelling for the fields the two paths are allowed to spell differently. */
function normal(modules: readonly ModuleManifest[]) {
  return modules.map((m) => ({
    ...m,
    tabs: m.tabs.map((t: TabSpec) => {
      const { probe, probes, nix, ...rest } = t
      const p = probe !== undefined ? [probe] : (probes ?? [])
      const n = nix === undefined ? [] : typeof nix === 'string' ? [nix] : [...nix].sort()
      return {
        ...rest,
        ...(p.length > 0 ? { probes: p } : {}),
        ...(n.length > 0 ? { nix: n } : {}),
      }
    }),
  }))
}

const states: Record<string, (id: string) => ModuleState> = {
  'everything on': () => 'on',
  'a shared page half off': (id) => (id === 'seerr' ? 'off' : 'on'),
  'pages off': (id) => (['tv', 'seerr', 'recyclarr', 'pihole'].includes(id) ? 'off' : 'on'),
  'pages absent': (id) => (['immich', 'stirling-pdf', 'getbased'].includes(id) ? 'absent' : 'on'),
  'a category gone': (id) => (['app-db', 'garage'].includes(id) ? 'absent' : 'on'),
}

describe('composeModules over the legacy answer', () => {
  for (const [name, state] of Object.entries(states)) {
    it(`draws today's rail: ${name}`, () => {
      const named = activeModules(MODULES, state, {
        'mail-relay': { label: 'Relay by Example', logo: '/example.svg' },
      })
      const { modules, missing } = composeModules(legacyTabs(MODULES, state), MODULES, named)
      expect(missing).toEqual([])
      const visible = named
        .map((m) => ({ ...m, tabs: m.tabs.filter((t) => !t.off) }))
        .filter((m) => m.tabs.length > 0)
      expect(normal(modules)).toEqual(normal(visible))
    })
  }

  it('keeps the categories in rail order and the pages in the answer’s order', () => {
    const tabs: ModuleTabs = {
      categories: {
        home: [
          { id: 'tools', state: 'on', owners: ['stirling-pdf'], probes: ['stirling-pdf'] },
          { id: 'house', state: 'off', owners: ['home-assistant'], probes: [] },
        ],
        ai: [{ id: 'providers', state: 'on', owners: [], probes: ['lemonade'] }],
      },
    }
    const { modules } = composeModules(tabs, MODULES)
    expect(modules.map((m) => m.id)).toEqual(['ai', 'home'])
    const home = modules[1]?.tabs ?? []
    expect(home.map((t) => t.id)).toEqual(['tools'])
    expect(modules[0]?.tabs[0]?.nix).toBeUndefined()
  })

  it('offers no page and no category that no trusted view draws (a missing binding)', () => {
    const tabs: ModuleTabs = {
      categories: {
        home: [
          { id: 'tools', state: 'on', owners: ['stirling-pdf'], probes: [] },
          { id: 'injected', state: 'on', owners: ['evil'], probes: [] },
        ],
        elsewhere: [{ id: 'page', state: 'on', owners: ['evil'], probes: [] }],
      },
    }
    const { modules, missing } = composeModules(tabs, MODULES)
    expect(modules.map((m) => m.id)).toEqual(['home'])
    expect(modules[0]?.tabs.map((t) => t.id)).toEqual(['tools'])
    expect(missing.sort()).toEqual(['elsewhere/page', 'home/injected'])
  })

  it('carries nothing a declaration says beyond the page id into the look', () => {
    const page = { id: 'tools', state: 'on' as const, owners: ['x'], probes: ['p'] }
    const tab = composeModules(
      { categories: { home: [{ ...page, label: '<script>' } as never] } },
      MODULES,
    ).modules[0]?.tabs[0]
    expect(tab?.label).toBe('Tools')
  })

  it('draws a generic page with its manifest’s name and a shipped mark only', () => {
    const page = {
      id: 'zot',
      state: 'on' as const,
      owners: ['registry'],
      probes: ['registry'],
      view: 'generic',
      label: 'Zot',
    }
    const draw = (extra: object) =>
      composeModules({ categories: { system: [{ ...page, ...extra }] } }, MODULES)
    expect(draw({ state: 'off' }).modules).toEqual([])
    const tab = draw({ logo: 'icon-zot.png' }).modules[0]?.tabs[0]
    expect(tab).toEqual({
      id: 'zot',
      label: 'Zot',
      logo: '/icon-zot.png',
      probes: ['registry'],
      nix: ['registry'],
    })
    // A mark that is not a file the UI ships is dropped, never fetched.
    for (const logo of ['https://x/y.svg', '../icon-zot.png', 'icon-zot.png?x', 'zot.svg'])
      expect(draw({ logo }).modules[0]?.tabs[0]?.logo).toBeUndefined()
    // A view this build does not ship is a missing binding.
    const unknown = draw({ view: 'custom' })
    expect(unknown.modules).toEqual([])
    expect(unknown.missing).toEqual(['system/zot'])
  })

  it('draws a page its module brought under the name it declares, only where the build has it', () => {
    const page = {
      id: 'tea',
      state: 'on' as const,
      owners: ['kettle'],
      probes: [],
      label: 'Tea',
      logo: 'icon-kettle.png',
      divider: true,
    }
    const tabs = { categories: { health: [page] } }
    const drawn = composeModules(tabs, MODULES, [], (c, t) => c === 'health' && t === 'tea')
    expect(drawn.missing).toEqual([])
    expect(drawn.modules[0]?.tabs).toEqual([
      { id: 'tea', label: 'Tea', logo: '/icon-kettle.png', dividerBefore: true, nix: ['kettle'] },
    ])
    // No page in this build draws it: a missing binding, as for any view.
    expect(composeModules(tabs, MODULES).missing).toEqual(['health/tea'])
    // Without a declared name it is no page of its module's either.
    const { label: _, ...bare } = page
    expect(
      composeModules({ categories: { health: [bare] } }, MODULES, [], () => true).missing,
    ).toEqual(['health/tea'])
  })
})

/* ── the manifests themselves ─────────────────────────────────────────── */

type Page = {
  category: string
  order?: number
  probes?: string[]
  join?: boolean
  view?: string
  label?: string
  divider?: boolean
}
type Def = { kind: string; name: string; icon: string; pages: Record<string, Page> }

const engine = join(fileURLToPath(new URL('.', import.meta.url)), '../../../..')
function definitions(roots: string[]): Record<string, Def> {
  const out: Record<string, Def> = {}
  for (const root of roots)
    for (const id of readdirSync(root)) {
      let raw: string
      try {
        raw = readFileSync(join(root, id, 'module.json'), 'utf8')
      } catch {
        continue
      }
      const m = JSON.parse(raw)
      out[id] = { kind: m.kind, name: m.name, icon: m.icon, pages: m.faces?.pages ?? {} }
    }
  return out
}

/** The controller's resolution (tabs.rs), for the test's own comparison. */
function resolve(defs: Record<string, Def>, enabled: (id: string) => boolean): ModuleTabs {
  const pages = new Map<
    string,
    {
      order: number
      probes: string[]
      owners: string[]
      on: boolean
      generic?: { view: string; label: string; logo: string }
      drawn?: { label: string; logo: string; divider?: true }
    }
  >()
  const entries = Object.entries(defs).flatMap(([id, d]) =>
    Object.entries(d.pages).map(([key, p]) => ({ id, d, key, p })),
  )
  for (const { id, d, key, p } of entries.filter((e) => e.p.join !== true))
    pages.set(`${p.category}/${key}`, {
      order: p.order ?? 0,
      probes: p.probes ?? [],
      owners: d.kind === 'core' ? [] : [id],
      on: d.kind === 'core' || enabled(id),
      ...(p.view === undefined ? {} : { generic: { view: p.view, label: d.name, logo: d.icon } }),
      ...(p.label === undefined
        ? {}
        : {
            drawn: {
              label: p.label,
              logo: d.icon,
              ...(p.divider === true ? { divider: true as const } : {}),
            },
          }),
    })
  for (const { id, key, p } of entries.filter((e) => e.p.join === true)) {
    const page = pages.get(`${p.category}/${key}`)
    if (page === undefined) continue
    page.owners.push(id)
    page.on ||= enabled(id)
  }
  const categories: ModuleTabs['categories'] = {}
  const sorted = [...pages.entries()].sort(
    ([a, x], [b, y]) => x.order - y.order || (a < b ? -1 : 1),
  )
  for (const [page, v] of sorted) {
    const [category = '', id = ''] = page.split('/')
    const list = categories[category] ?? []
    categories[category] = list
    list.push({
      id,
      state: v.on ? 'on' : 'off',
      owners: v.owners.sort(),
      probes: v.probes,
      ...(v.generic ?? {}),
      ...(v.drawn ?? {}),
    })
  }
  return {
    categories: Object.fromEntries(Object.entries(categories).sort(([a], [b]) => (a < b ? -1 : 1))),
  }
}

describe('the modules’ manifests', () => {
  const defs = definitions([join(engine, 'nix/modules'), join(engine, 'nix/stacks')])

  it('select only pages a trusted view draws', () => {
    const { missing } = composeModules(
      resolve(defs, () => true),
      MODULES,
    )
    expect(missing).toEqual([])
  })

  it('place the engine’s pages where the UI lists them', () => {
    const today = legacyTabs(MODULES, () => 'on').categories
    for (const [category, pages] of Object.entries(own(resolve(defs, () => true)).categories)) {
      const order = (today[category] ?? []).map((p) => p.id)
      const ids = pages.map((p) => p.id)
      expect(ids).toEqual(order.filter((id) => ids.includes(id)))
    }
  })

  it('lose a page whose modules are all switched off to `off`, and keep the box’s own on', () => {
    const r = resolve(defs, (id) => id !== 'stirling-pdf')
    expect(r.categories.home?.find((p) => p.id === 'tools')?.state).toBe('off')
    expect(
      composeModules(r, MODULES)
        .modules.find((m) => m.id === 'home')
        ?.tabs.some((t) => t.id === 'tools'),
    ).toBeFalsy()
    expect(r.categories.system?.every((p) => p.state === 'on')).toBe(true)
  })

  // With the host's private modules beside the engine's, the manifests are
  // the rail, id by id (6.6.1's proof before): PRIVATE_MODULES=<config>/modules.
  const priv = process.env.PRIVATE_MODULES
  it.skipIf(priv === undefined)('with the host’s modules, equal today’s rail id by id', () => {
    const all = definitions([
      join(engine, 'nix/modules'),
      join(engine, 'nix/stacks'),
      priv as string,
    ])
    // The manifests name only the engine's own modules (6.6.3, "the engine
    // names no stack outside its catalog"): every other owner of a page is a
    // host module that declares it, and the rail takes owners from faces.
    const host = definitions([priv as string])
    const declares = (id: string, category: string, page: string) =>
      host[id]?.pages[page]?.category === category
    const got = own(resolve(all, () => true)).categories
    const today = legacyTabs(MODULES, () => 'on').categories
    const strip = (c: Record<string, ModuleTabs['categories'][string]>) =>
      Object.fromEntries(
        Object.entries(c).map(([k, ps]) => [k, ps.map(({ owners: _o, ...p }) => p)]),
      )
    expect(strip(got)).toEqual(strip(today))
    for (const [category, pages] of Object.entries(got)) {
      for (const p of pages) {
        const was = today[category]?.find((t) => t.id === p.id)?.owners ?? []
        expect(p.owners).toEqual(expect.arrayContaining(was))
        for (const extra of p.owners.filter((o) => !was.includes(o))) {
          expect(declares(extra, category, p.id), `${category}.${p.id}: ${extra}`).toBe(true)
        }
      }
    }
  })

  // 6.6.3: a page with no category row is drawn by its module's own page,
  // under the name it declares, and only where this build gathered one.
  it.skipIf(priv === undefined)(
    'with the host’s modules, draw every named page from its module',
    () => {
      const all = definitions([
        join(engine, 'nix/modules'),
        join(engine, 'nix/stacks'),
        priv as string,
      ])
      const r = resolve(all, () => true)
      const named = Object.values(r.categories)
        .flat()
        .filter((p) => p.label !== undefined)
      expect(named.length).toBeGreaterThan(0)
      const { missing } = composeModules(r, MODULES, [], (c, t) => drawnBy(c, t).length > 0)
      expect(missing).toEqual([])
    },
  )

  // 6.6.2: pages with no UI code of their own, the generic view drawing them.
  it('give three modules that had no page a generic one, beside today’s', () => {
    const r = resolve(defs, () => true)
    const generic = Object.entries(r.categories).flatMap(([c, ps]) =>
      ps.filter((p) => p.view !== undefined).map((p) => `${c}/${p.id}:${p.owners.join()}`),
    )
    expect(generic.sort()).toEqual([
      'network/speed:myspeed',
      'system/verdaccio:verdaccio',
      'system/zot:registry',
    ])
    const today = legacyTabs(MODULES, () => 'on').categories
    for (const g of generic) {
      const [category = '', rest = ''] = g.split('/')
      const id = rest.split(':')[0]
      expect(today[category]?.some((p) => p.id === id)).toBe(false)
    }
    const { modules, missing } = composeModules(r, MODULES)
    expect(missing).toEqual([])
    const zot = modules.find((m) => m.id === 'system')?.tabs.find((t) => t.id === 'zot')
    expect(zot).toMatchObject({ label: 'Zot', logo: '/icon-zot.png', nix: ['registry'] })
  })
})

/** The pages drawn by their own view: today's rail, without 6.6.2's generic ones
 * or the pages a module draws under the name it declares (6.6.3). */
function own(tabs: ModuleTabs): ModuleTabs {
  return {
    categories: Object.fromEntries(
      Object.entries(tabs.categories)
        .map(
          ([c, ps]) =>
            [c, ps.filter((p) => p.view === undefined && p.label === undefined)] as const,
        )
        .filter(([, ps]) => ps.length > 0),
    ),
  }
}
