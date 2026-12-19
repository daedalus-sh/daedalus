import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { nixModulesOf } from './manifest'
import {
  inTabOrder,
  mergeSlices,
  type PageOption,
  pageFile,
  pagesByTab,
  pagesOn,
  partsOf,
  switchOf,
} from './pages'
import { moduleById } from './registry'

const app = new URL('../../..', import.meta.url).pathname
const gathered = join(app, 'src/module-pages')

describe('a module page', () => {
  it('is named by its file: module, category and tab; anything else is a helper', () => {
    expect(pageFile('../../module-pages/grocy/health.pantry.page.tsx')).toEqual({
      module: 'grocy',
      category: 'health',
      tab: 'pantry',
    })
    expect(pageFile('../../module-pages/grocy/shared.tsx')).toBeNull()
    expect(pageFile('../../module-pages/grocy/lib/health.pantry.page.tsx')).toBeNull()
  })

  it('lists every module that draws a tab, in the order the tab lists its nix modules', () => {
    const pages = pagesByTab({
      '../../module-pages/b/media.wanted.page.tsx': 2,
      '../../module-pages/a/media.wanted.page.tsx': 1,
      '../../module-pages/c/media.wanted.page.tsx': 3,
    }).get('media/wanted')
    expect(inTabOrder(pages ?? [], ['c', 'a']).map((p) => p.module)).toEqual(['c', 'a', 'b'])
    expect(pagesByTab({}).size).toBe(0)
  })

  it('merges the slices of a tab, refusing a key two of them answer', () => {
    expect(
      mergeSlices([
        { from: 'media', fields: { vpn: 1 } },
        { from: 'a', fields: { qbt: 2 } },
      ]),
    ).toEqual({ vpn: 1, qbt: 2 })
    expect(() =>
      mergeSlices([
        { from: 'a', fields: { version: 1 } },
        { from: 'b', fields: { version: 2 } },
      ]),
    ).toThrow(/b and a both answer `version`/)
  })

  it('merges a shared table by its disjoint keys, and joins shared rows in order', () => {
    const tv = { available: { qbt: 1, nzb: 2 }, rows: ['a'] }
    expect(
      mergeSlices([
        { from: 'tv', fields: tv },
        { from: 'shelf', fields: { available: { shelfmark: 3 }, rows: ['b'] } },
      ]),
    ).toEqual({ available: { qbt: 1, nzb: 2, shelfmark: 3 }, rows: ['a', 'b'] })
    // A slice is never written through: the merge holds copies.
    expect(tv).toEqual({ available: { qbt: 1, nzb: 2 }, rows: ['a'] })
    expect(() =>
      mergeSlices([
        { from: 'a', fields: { available: { qbt: 1 } } },
        { from: 'b', fields: { available: { qbt: 2 } } },
      ]),
    ).toThrow(/b and a both answer `available\.qbt`/)
  })

  // Every page this build gathered (scripts/module-pages.mjs) draws a tab
  // with a module that fronts it: one its category lists or whose module joins
  // it in faces (host/modules.ts `frontedBy`: a box module names its own join,
  // the engine's row need not), or one with no category row whose module
  // declares it, under its own name, in faces.
  const files = existsSync(gathered)
    ? readdirSync(gathered, { recursive: true, encoding: 'utf8' }).map((f) => `module-pages/${f}`)
    : []
  it.each(files.filter((f) => pageFile(f) !== null))('%s draws a tab its module fronts', (f) => {
    const { module, category, tab } = pageFile(f) ?? { module: '', category: '', tab: '' }
    const spec = moduleById(category)?.tabs.find((t) => t.id === tab)
    const page = declaredPage(module, tab)
    if (spec !== undefined) {
      if (page?.join === true) expect(page.category).toBe(category)
      else expect(nixModulesOf(spec)).toContain(module)
      return
    }
    expect(page, `${category}/${tab} is no tab`).toBeDefined()
    expect(page?.category).toBe(category)
    expect(typeof page?.label, `${module} names no ${category}/${tab}`).toBe('string')
  })

  it('feeds a tab from a data file named like its view', () => {
    expect(pageFile('../module-pages/grocy/health.pantry.data.ts', 'data')).toEqual({
      module: 'grocy',
      category: 'health',
      tab: 'pantry',
    })
    expect(pageFile('../module-pages/grocy/health.pantry.page.tsx', 'data')).toBeNull()
    expect(pageFile('../module-pages/grocy/health.pantry.data.ts')).toBeNull()
  })

  // A data file runs on the server with the module's calls handed to it
  // (host/modules.ts), so it reaches nothing but its own folder: no server
  // code, no shell, no other module. Type imports are erased and allowed.
  // And it feeds a view: data with no page beside it draws nothing.
  it.each(files.filter((f) => pageFile(f, 'data') !== null))(
    '%s imports only its own folder and feeds a view beside it',
    (f) => {
      const text = readFileSync(join(app, 'src', f), 'utf8')
      const specs = [
        ...text.matchAll(/^\s*(?:import|export)\s+(?!type\b)[^'"]*?from\s+['"]([^'"]+)['"]/gm),
        ...text.matchAll(/\bimport\(\s*['"]([^'"]+)['"]\s*\)/g),
      ].map((m) => m[1] ?? '')
      expect(specs.filter((s) => !s.startsWith('./'))).toEqual([])
      expect(existsSync(join(app, 'src', f.replace(/\.data\.ts$/, '.page.tsx')))).toBe(true)
    },
  )
})

describe('a switch tab', () => {
  const opt = (value: string, extra: Partial<PageOption<{ on: string[] }>> = {}) => ({
    value,
    label: value,
    ...extra,
  })
  const category = {
    module: 'media',
    View: 'rest',
    yields: true,
    options: [opt('seerr'), opt('sonarr'), opt('bazarr')],
  }

  it('is stacked sections when no part offers an option', () => {
    expect(switchOf([{ module: 'a', View: 'a' }], {}, undefined)).toBeNull()
  })

  it("gives a page the category's option, in the category's place", () => {
    const bar = switchOf(
      [category, { module: 'tv', View: 'tv', options: [opt('bazarr'), opt('qbt')] }],
      {},
      'bazarr',
    )
    expect(bar?.options.map((o) => o.value)).toEqual(['seerr', 'sonarr', 'bazarr', 'qbt'])
    expect(bar?.current).toEqual({
      part: expect.objectContaining({ module: 'tv' }),
      option: 'bazarr',
    })
  })

  it('falls back to the first option shown when the selection is gone', () => {
    const shown = (d: { on: string[] }) => d.on.includes('sonarr')
    const parts = [
      {
        module: 'm',
        View: 'm',
        options: [opt('seerr', { shown: () => false }), opt('sonarr', { shown })],
      },
    ]
    expect(switchOf(parts, { on: ['sonarr'] }, 'seerr')?.current?.option).toBe('sonarr')
    expect(switchOf(parts, { on: [] }, undefined)?.current).toBeNull()
  })

  it('reads each dot from the payload and draws option-less parts beside the switch', () => {
    const bar = switchOf(
      [
        { module: 'm', View: 'm', options: [opt('x', { dot: (d) => d.on.length > 0 })] },
        { module: 'n', View: 'n' },
      ],
      { on: [] },
      undefined,
    )
    expect(bar?.options[0]?.dot).toBe(false)
    expect(bar?.always.map((p) => p.module)).toEqual(['n'])
  })

  it('draws a part beside only the options it names', () => {
    // A service's MCP server, moved out to its own module: drawn under its
    // service alone, never under every option of the tab.
    const tab = {
      module: 'tab',
      View: 'rest',
      yields: true,
      options: [opt('a'), opt('b'), opt('c')],
    }
    const parts = [tab, { module: 'a-tools', View: 'tools', beside: ['a'] }]
    expect(switchOf(parts, {}, 'a')?.always.map((p) => p.module)).toEqual(['a-tools'])
    expect(switchOf(parts, {}, undefined)?.always.map((p) => p.module)).toEqual(['a-tools'])
    expect(switchOf(parts, {}, 'b')?.always).toEqual([])
    expect(switchOf(parts, {}, 'c')?.always).toEqual([])
  })

  it('refuses two pages offering one option', () => {
    const page = (module: string) => ({ module, View: module, options: [opt('x')] })
    expect(() => switchOf([page('a'), page('b')], {}, undefined)).toThrow(/offered by a and b/)
  })
})

describe('a page of a module switched off', () => {
  const page = (module: string) => ({ module, category: 'ai', tab: 'consumers' })
  const state = (m: string) => (m === 'n8n' ? 'off' : m === 'gone' ? 'absent' : 'on')

  it('does not run: its calls are not declared on the box', () => {
    expect(pagesOn([page('open-webui'), page('n8n'), page('gone')], state)).toEqual([
      page('open-webui'),
    ])
  })

  it('is not drawn, while the category’s own part always is', () => {
    const parts = [
      { module: 'ai', View: 'ai', yields: true },
      { module: 'open-webui', View: 'owui' },
      { module: 'n8n', View: 'n8n' },
    ]
    expect(partsOf(parts, ['open-webui']).map((p) => p.module)).toEqual(['ai', 'open-webui'])
    expect(partsOf(parts, []).map((p) => p.module)).toEqual(['ai'])
    expect(partsOf(parts, undefined)).toEqual(parts)
  })
})

/** The page a module's own module.json declares, from the engine's catalog or the host's. */
function declaredPage(
  module: string,
  tab: string,
): { category?: string; label?: unknown; join?: unknown } | undefined {
  const dirs = [join(app, '../nix/modules'), process.env.PRIVATE_MODULES ?? '']
  for (const dir of dirs) {
    const file = join(dir, module, 'module.json')
    if (dir === '' || !existsSync(file)) continue
    const def = JSON.parse(readFileSync(file, 'utf8')) as {
      faces?: { pages?: Record<string, { category?: string; label?: unknown; join?: unknown }> }
    }
    return def.faces?.pages?.[tab]
  }
  return undefined
}
