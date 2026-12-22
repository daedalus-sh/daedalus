// The browser's build, in a temporary copy of the tree.
import { execFileSync } from 'node:child_process'
import { cpSync, mkdirSync, mkdtempSync, renameSync, rmSync, symlinkSync } from 'node:fs'
import { join, resolve } from 'node:path'

const app = resolve(import.meta.dirname, '../ui')
const stage = mkdtempSync(join(app, '.controller-'))
const src = join(stage, 'src')
const output = join(app, 'dist/controller')
const run = (cmd, ...args) =>
  execFileSync(join(app, 'node_modules/.bin', cmd), args, { cwd: stage, stdio: 'inherit' })

try {
  for (const file of ['package.json', 'tsconfig.json', 'tsr.config.json', 'src']) {
    cpSync(join(app, file), join(stage, file), {
      recursive: true,
      filter: (p) => !p.endsWith('.test.ts') && !p.endsWith('routeTree.gen.ts'),
    })
  }
  symlinkSync(join(app, 'public'), join(stage, 'public'), 'dir')
  for (const file of ['main.tsx', 'vite.config.ts', 'index.html']) {
    cpSync(join(import.meta.dirname, file), join(file === 'main.tsx' ? src : stage, file))
  }
  cpSync(join(import.meta.dirname, 'client.test.mjs'), join(src, 'client.test.mjs'))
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
  console.log('Controller build done')
} finally {
  rmSync(stage, { recursive: true, force: true })
}
