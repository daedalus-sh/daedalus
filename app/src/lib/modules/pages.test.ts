import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs'
import { join, relative } from 'node:path'
import { describe, expect, it } from 'vitest'
import { nixModulesOf } from './manifest'
import { pageFile, pagesByTab } from './pages'
import { moduleById } from './registry'

const app = new URL('../../..', import.meta.url).pathname
const engine = join(app, '..')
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

  it('draws a tab alone: two modules drawing one tab is refused', () => {
    expect(() =>
      pagesByTab({
        '../../module-pages/a/health.pantry.page.tsx': 1,
        '../../module-pages/b/health.pantry.page.tsx': 2,
      }),
    ).toThrow(/two module pages: a and b/)
    expect(pagesByTab({}).size).toBe(0)
  })

  // Every page this build gathered (scripts/module-pages.mjs) draws a tab its
  // category declares, and lives with a module that fronts that tab.
  const files = existsSync(gathered)
    ? readdirSync(gathered, { recursive: true, encoding: 'utf8' }).map((f) => `module-pages/${f}`)
    : []
  it.each(files.filter((f) => pageFile(f) !== null))('%s draws a tab its module fronts', (f) => {
    const { module, category, tab } = pageFile(f) ?? { module: '', category: '', tab: '' }
    const spec = moduleById(category)?.tabs.find((t) => t.id === tab)
    expect(spec, `${category}/${tab} is no tab`).toBeDefined()
    expect(spec === undefined ? [] : nixModulesOf(spec)).toContain(module)
  })
})

// The card's proof (6.6.3): the engine's tree names no stack of this box.
// Only a box knows its stacks, so the test runs where its config's modules are
// named: PRIVATE_MODULES=<config>/modules, as for faces.test.ts.
const priv = process.env.PRIVATE_MODULES

/** What is not the engine's own source: installs, builds, and the gathered pages. */
const SKIP_DIRS = new Set([
  '.git',
  'node_modules',
  '.pnpm-store',
  '.corepack',
  'target',
  'dist',
  '.output',
  '.tanstack',
  '.vite',
  'module-pages',
  'result',
])
const BINARY = /\.(?:png|jpe?g|gif|ico|webp|avif|woff2?|ttf|otf|pdf|zip|gz|car|mp4|mov|webm|bin)$/i

function walk(dir: string, out: string[] = []): string[] {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    if (e.isDirectory()) {
      if (!SKIP_DIRS.has(e.name)) walk(join(dir, e.name), out)
    } else if (e.isFile() && !BINARY.test(e.name)) {
      const p = join(dir, e.name)
      if (statSync(p).size < 2_000_000) out.push(p)
    }
  }
  return out
}

describe.skipIf(priv === undefined)('the engine', () => {
  it('names no stack of this box', () => {
    const ids = readdirSync(priv as string, { withFileTypes: true })
      .filter((e) => e.isDirectory() && existsSync(join(priv as string, e.name, 'module.json')))
      .map((e) => e.name)
    const texts = walk(engine).map((p) => ({
      path: relative(engine, p),
      text: readFileSync(p, 'utf8'),
    }))
    const named: Record<string, string[]> = {}
    for (const id of ids) {
      const word = new RegExp(`(?<![A-Za-z0-9_-])${id.replace(/-/g, '\\-')}(?![A-Za-z0-9_-])`)
      const where = texts.filter((t) => word.test(t.text)).map((t) => t.path)
      if (where.length > 0) named[id] = where.sort()
    }
    const where = Object.entries(named).map(
      ([id, files]) => `${id} (${files.length}): ${files.slice(0, 4).join(', ')}`,
    )
    expect(Object.keys(named), `the engine names:\n${where.join('\n')}`).toEqual([])
  })
})
