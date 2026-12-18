import { createHash } from 'node:crypto'
import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs'
import { join, relative } from 'node:path'
import { describe, expect, it } from 'vitest'

// The card's proof (6.6.3): the engine names no stack of the box that runs it
// outside its own catalog. A stack the engine has code for joins the catalog
// (`nix/modules/<id>`); every other one keeps its page, its reads and its
// release sources beside its module in the box's own repo.
//
// Only a box knows its stacks, so the test runs where its config's modules
// are named: PRIVATE_MODULES=<config>/modules. A stack is a directory there
// with a module.json; its names are its id and the names of what it runs, as
// identifiers (a whole word in a file, or a segment of a file's path).
//
// Until the last of them has moved, the names the engine still carries are a
// reviewed list that may only get shorter (`box-names.json`). It holds each
// (name, file) pair as a sha256 digest, with the count of lines that name it,
// so the list names nothing itself. A new pair fails, and so does a pair that
// grew. Run with UPDATE_BOX_NAMES=1 to write the list from the tree, after a
// move took names out: the diff then shows only removals.
//
// Exempt, by the operator's ruling: the database's migration history, which
// is shipped and cannot be rewritten, and the public website's list of what a
// box can run.

const app = new URL('../../..', import.meta.url).pathname
const engine = join(app, '..')
const listFile = join(app, 'src/lib/modules/box-names.json')
const priv = process.env.PRIVATE_MODULES

/** What is not the engine's own source: installs, builds, the gathered pages, and the exempt trees. */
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
const EXEMPT = [/^app\/drizzle\//, /^website\//]
/** Generated in the tree by a build or a dev server, not tracked. */
const GENERATED = new Set(['app/src/routeTree.gen.ts'])
const BINARY = /\.(?:png|jpe?g|gif|ico|webp|avif|woff2?|ttf|otf|pdf|zip|gz|car|mp4|mov|webm|bin)$/i

function walk(dir: string, out: string[] = []): string[] {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    if (e.isDirectory()) {
      if (!SKIP_DIRS.has(e.name)) walk(join(dir, e.name), out)
    } else if (e.isFile()) {
      out.push(join(dir, e.name))
    }
  }
  return out
}

/** A stack's names: its id, and what its manifest runs and pins. */
function stackNames(root: string): string[] {
  const names = new Set<string>()
  for (const e of readdirSync(root, { withFileTypes: true })) {
    const manifest = join(root, e.name, 'module.json')
    if (!e.isDirectory() || !existsSync(manifest)) continue
    names.add(e.name)
    const m = JSON.parse(readFileSync(manifest, 'utf8')) as {
      runs?: Record<string, unknown>
      components?: Record<string, unknown>
    }
    for (const n of [...Object.keys(m.runs ?? {}), ...Object.keys(m.components ?? {})]) {
      names.add(n)
    }
  }
  return [...names].sort()
}

const digest = (name: string, path: string) =>
  createHash('sha256').update(`${name}\t${path}`).digest('hex')

/** Each (name, file) the tree carries, as its digest → how many lines (and the path) name it. */
function carried(names: readonly string[]): Record<string, number> {
  const words = names.map((n) => ({
    n,
    re: new RegExp(`(?<![A-Za-z0-9_-])${n.replace(/[-.]/g, '\\$&')}(?![A-Za-z0-9_-])`),
  }))
  const out: Record<string, number> = {}
  for (const p of walk(engine)) {
    const path = relative(engine, p)
    if (EXEMPT.some((r) => r.test(path)) || GENERATED.has(path)) continue
    const segments = path.split('/')
    const text = BINARY.test(path) || statSync(p).size >= 2_000_000 ? '' : readFileSync(p, 'utf8')
    const lines = text.split('\n')
    for (const { n, re } of words) {
      const inPath = segments.some((s) => re.test(s)) ? 1 : 0
      const count = inPath + lines.filter((l) => re.test(l)).length
      if (count > 0) out[digest(n, path)] = count
    }
  }
  return out
}

describe.skipIf(priv === undefined)('the engine', () => {
  it('names no stack of this box beyond the reviewed list, which only shrinks', () => {
    const now = carried(stackNames(priv as string))
    if (process.env.UPDATE_BOX_NAMES === '1') {
      const sorted = Object.fromEntries(Object.entries(now).sort(([a], [b]) => (a < b ? -1 : 1)))
      writeFileSync(listFile, `${JSON.stringify(sorted, null, 2)}\n`)
    }
    const known = JSON.parse(readFileSync(listFile, 'utf8')) as Record<string, number>
    const grew = Object.entries(now).filter(([h, n]) => n > (known[h] ?? 0))
    expect(grew.length, `${grew.length} (name, file) pairs are new or grew`).toBe(0)
  })
})
