// What the browser bundle may hold. The app is a browser UI: the controller
// answers every operation (server/fn.ts), so a value import that leads to a
// node builtin, drizzle or `process.env` is a mistake. What still needs the
// machine is the schema the migrations are generated from (host/schema.ts).
//
// `import type` and `export type` are no edge: `verbatimModuleSyntax` erases
// them whole, which is what lets a page name a host file's shape.
// `import { type X }` is one: `import {} from` is still emitted, and loads it.

import { readdirSync, readFileSync, statSync } from 'node:fs'
import { dirname, join, relative, resolve } from 'node:path'
import { describe, expect, it } from 'vitest'

const SRC = 'src'

function walk(dir: string, out: string[] = []): string[] {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const p = join(dir, entry.name)
    if (entry.isDirectory()) walk(p, out)
    else if (/\.tsx?$/.test(entry.name)) out.push(p)
  }
  return out
}

// The shipped graph only. `routeTree.gen.ts` is generated and gitignored;
// `*.test.ts` always runs in node, is imported by nothing, and is allowed its
// `node:fs` and its mocks.
const files = walk(SRC)
  .filter((f) => !f.endsWith('routeTree.gen.ts') && !/\.test\.tsx?$/.test(f))
  .sort()

const stripComments = (src: string) =>
  src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|[^:'"`\\])\/\/[^\n]*/g, '$1')

// An import/export clause never contains `;` or `=`, which is what keeps this
// from running off the end of a statement and finding some later `from`.
const FROM = /(?:^|\n)\s*(import|export)(\s+type\b)?([^;=]*?)(?<![.\w])from\s*['"]([^'"]+)['"]/g
const SIDE_EFFECT = /(?:^|\n)\s*import\s*['"]([^'"]+)['"]/g
type Module = {
  statics: string[]
  usesProcessEnv: boolean
  inlinesEnv: boolean
}

const parsed = new Map<string, Module>()
for (const f of files) {
  const src = stripComments(readFileSync(f, 'utf8'))
  const statics: string[] = []
  for (const m of src.matchAll(FROM)) if (!m[2]) statics.push(m[4] as string)
  for (const m of src.matchAll(SIDE_EFFECT)) statics.push(m[1] as string)
  parsed.set(f, {
    statics,
    usesProcessEnv: /process\.env/.test(src),
    inlinesEnv: /import\.meta\.env\.VITE_/.test(src),
  })
}

/** Extensionless relative imports, resolved the way Vite's resolver does. */
function resolveSpec(from: string, spec: string): string | null {
  // @daedalus/ui/*, the name a module page reaches the shell by (tsconfig.json).
  const shell = spec.startsWith('@daedalus/ui/') ? join(SRC, spec.slice(13)) : null
  if (shell === null && !spec.startsWith('.')) return null
  const base = shell ?? resolve(dirname(from), spec)
  for (const c of [
    base,
    `${base}.ts`,
    `${base}.tsx`,
    join(base, 'index.ts'),
    join(base, 'index.tsx'),
  ]) {
    try {
      if (statSync(c).isFile()) return relative(process.cwd(), c)
    } catch {
      // not this candidate
    }
  }
  return null
}

const isNodeBuiltin = (s: string) => s.startsWith('node:')
const isDatabase = (s: string) => s === 'postgres' || s.startsWith('drizzle-orm')

/** Why a module needs the machine, or null if it does not. */
function ownReason(f: string): string | null {
  const mod = parsed.get(f)
  if (!mod) return null
  const builtins = mod.statics.filter(isNodeBuiltin)
  if (builtins.length > 0) return `imports ${builtins.join(', ')}`
  const db = mod.statics.filter(isDatabase)
  if (db.length > 0) return `imports ${db.join(', ')}`
  if (mod.usesProcessEnv) return 'reads process.env'
  return null
}

const edges = new Map<string, string[]>(
  files.map((f) => [
    f,
    (parsed.get(f)?.statics ?? [])
      .map((s) => resolveSpec(f, s))
      .filter((t): t is string => t !== null),
  ]),
)

// The taint set: modules that need the machine, plus every module that
// statically imports one.
const reason = new Map<string, string>()
for (const f of files) {
  const own = ownReason(f)
  if (own !== null) reason.set(f, own)
}
for (let moved = true; moved; ) {
  moved = false
  for (const [f, deps] of edges) {
    if (reason.has(f)) continue
    const tainted = deps.find((d) => reason.has(d))
    if (tainted !== undefined) {
      reason.set(f, `imports ${tainted}`)
      moved = true
    }
  }
}

/**
 * A static import chain from `f` into the taint set: the first tainted edge
 * at each step, so a real path but not necessarily the shortest.
 */
function chain(f: string): string[] {
  const path = [f]
  for (let at = f; ; ) {
    const next = (edges.get(at) ?? []).find((d) => reason.has(d))
    if (next === undefined) return path
    path.push(next)
    at = next
  }
}

describe('the host boundary', () => {
  it('finds the code it is supposed to be checking', () => {
    // A parser that silently matched nothing would make the assertions below
    // pass for the wrong reason.
    expect(files.length).toBeGreaterThan(250)
    expect(reason.has('src/host/schema.ts')).toBe(true)
  })

  it('never lets a page reach a module that needs the machine', () => {
    const offenders = files
      .filter((f) => !f.startsWith('src/host/') && reason.has(f))
      .map(
        (f) => `${f}\n    ${chain(f).join('\n    → ')}\n    (${reason.get(chain(f).at(-1) ?? f)})`,
      )
    expect(offenders, offenders.join('\n\n')).toEqual([])
  })

  it('keeps configuration out of import.meta.env', () => {
    // Vite inlines `import.meta.env.VITE_*` at build time. The box's identity
    // is the root loader's data, the controller's answer (lib/site.ts).
    const offenders = files.filter((f) => parsed.get(f)?.inlinesEnv === true)
    expect(offenders, offenders.join('\n')).toEqual([])
  })
})
