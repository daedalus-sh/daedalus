import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'

// An integration is one folder (phase 8): its manifest has an `agent`, and
// what the shell shows of it comes from its page folder's `service.ts`.

const ui = new URL('../../..', import.meta.url).pathname
const modules = join(ui, '../nix/modules')

const ids = existsSync(modules)
  ? readdirSync(modules).filter((id) => {
      const f = join(modules, id, 'module.json')
      return existsSync(f) && 'agent' in JSON.parse(readFileSync(f, 'utf8'))
    })
  : []

describe.skipIf(ids.length === 0)('an integration', () => {
  it('is named by no file of the shell', () => {
    const named = new RegExp(`['"\`/](${ids.join('|')})['"\`/]`)
    const files = readdirSync(join(ui, 'src'), { recursive: true, encoding: 'utf8' }).filter(
      (f) => /\.tsx?$/.test(f) && !/\.test\.tsx?$/.test(f) && !f.startsWith('module-pages/'),
    )
    expect(files.filter((f) => named.test(readFileSync(join(ui, 'src', f), 'utf8')))).toEqual([])
  })
})
