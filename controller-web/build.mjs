// Build beside the existing Start image. Only the temporary tree is rewritten.
import { execFileSync } from 'node:child_process'
import {
  cpSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  renameSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs'
import { createRequire } from 'node:module'
import { join, resolve } from 'node:path'
import operations from './operations.json' with { type: 'json' }
import routes from './routes.json' with { type: 'json' }

const app = resolve(import.meta.dirname, '../app')
const ts = createRequire(join(app, 'package.json'))('typescript')
const stage = mkdtempSync(join(app, '.controller-'))
const src = join(stage, 'src')
const output = join(app, 'dist/controller')
const read = (file) => readFileSync(file, 'utf8')
const names = (dir) => readdirSync(dir).filter((f) => f.endsWith('.ts') && !f.endsWith('.test.ts'))
const run = (cmd, ...args) =>
  execFileSync(join(app, 'node_modules/.bin', cmd), args, { cwd: stage, stdio: 'inherit' })

function operationsForBrowser() {
  const server = join(src, 'server')
  renameSync(server, join(src, 'legacy'))
  mkdirSync(server)
  const pending = new Map(Object.entries(operations))
  for (const file of names(join(src, 'legacy'))) {
    if (file === 'fn.ts') continue
    const mod = file.slice(0, -3)
    const source = ts.createSourceFile(
      file,
      read(join(src, 'legacy', file)),
      ts.ScriptTarget.Latest,
    )
    const out = [`export type * from '../legacy/${mod}'`, "import {bind} from '../client'"]
    for (const stmt of source.statements) {
      if (
        !ts.isVariableStatement(stmt) ||
        !stmt.modifiers?.some((m) => m.kind === ts.SyntaxKind.ExportKeyword)
      )
        continue
      for (const decl of stmt.declarationList.declarations) {
        const name = decl.name.getText(source)
        const builder = decl.initializer?.getText(source).match(/^(readFn|adminFn|publicFn)\b/)?.[1]
        const entry = Array.from(pending).find(([, v]) => v[0] === mod && v[1] === name)
        if (!entry || !builder || entry[1][2] !== builder)
          throw Error(`Unmapped server export ${file} ${name}`)
        const [id, [, , , mode]] = entry
        if (
          !/^[a-z][a-z0-9_.]*$/.test(id) ||
          !['R', 'W'].includes(mode) ||
          (builder === 'readFn' && mode !== 'R')
        )
          throw Error(id)
        pending.delete(id)
        out.push(
          `export const ${name}=bind<typeof import('../legacy/${mod}').${name}>('${id}','${mode}')`,
        )
      }
    }
    writeFileSync(join(server, file), out.join('\n'))
  }
  if (pending.size) throw Error('Stale operations ' + [...pending.keys()])
}

function separateRoutes() {
  const pending = new Map(Object.entries(routes))
  for (const file of names(join(src, 'routes'))) {
    const path = join(src, 'routes', file)
    const body = read(path)
    const route = body.match(/createFileRoute\('([^']+)'\)/)?.[1].replace('settings_/', 'settings/')
    const methods = [...body.matchAll(/\b(ANY|GET|POST|PUT|PATCH|DELETE|OPTIONS|HEAD)\s*:/g)]
      .map((m) => m[1])
      .sort()
      .join(' ')
    if (!route || !methods || pending.get(route)?.[0] !== methods)
      throw Error('Unclassified HTTP route ' + file)
    pending.delete(route)
    rmSync(path)
  }
  if (pending.size) throw Error('Missing routes ' + [...pending.keys()])
}

try {
  for (const file of ['package.json', 'tsconfig.json', 'tsr.config.json', 'src']) {
    cpSync(join(app, file), join(stage, file), {
      recursive: true,
      filter: (p) => !p.endsWith('.test.ts') && !p.endsWith('routeTree.gen.ts'),
    })
  }
  symlinkSync(join(app, 'public'), join(stage, 'public'), 'dir')
  for (const file of ['client.ts', 'main.tsx', 'vite.config.ts', 'index.html']) {
    cpSync(
      join(import.meta.dirname, file),
      join(file === 'client.ts' || file === 'main.tsx' ? src : stage, file),
    )
  }
  cpSync(join(import.meta.dirname, 'client.test.mjs'), join(src, 'client.test.mjs'))
  cpSync(join(import.meta.dirname, 'root.tsx'), join(src, 'routes/__root.tsx'))
  operationsForBrowser()
  separateRoutes()
  cpSync(join(import.meta.dirname, 'operations.json'), join(src, 'operations.json'))
  cpSync(join(import.meta.dirname, 'operations.ts'), join(src, 'operations.ts'))
  execFileSync(process.execPath, ['--test', 'src/client.test.mjs'], {
    cwd: stage,
    stdio: 'inherit',
  })
  run('tsr', 'generate')
  run('tsc', '--noEmit')
  run('vite', 'build')
  mkdirSync(join(app, 'dist'), { recursive: true })
  rmSync(output, { recursive: true, force: true })
  renameSync(join(stage, 'dist'), output)
  console.log(
    'Controller build:',
    Object.keys(operations).length,
    'operations,',
    Object.keys(routes).length,
    'separate HTTP routes',
  )
} finally {
  rmSync(stage, { recursive: true, force: true })
}
