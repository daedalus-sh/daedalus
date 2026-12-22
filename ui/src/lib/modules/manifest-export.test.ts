// Holds the controller's copy of the module manifests to the registry.
//
// The rail, the shell and the palette are answered by the controller since
// 6.5.6, from `agent/src/service/web/site/modules-manifest.json`: the
// manifests under src/modules/*/manifest.ts as JSON, in rail order. A
// manifest is data (manifest.ts says so), so the copy is exact; this test
// fails when a manifest changes and the copy does not.
//
// To refresh the copy after editing a manifest:
//   UPDATE_MODULES_MANIFEST=1 pnpm exec vitest run src/lib/modules/manifest-export.test.ts
import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { MODULES } from './registry'

const FILE = 'agent/src/service/web/site/modules-manifest.json'

function enginePath(path: string): string {
  const found = [
    fileURLToPath(new URL(`../../../../${path}`, import.meta.url)),
    `/engine/${path}`,
  ].find((p) => existsSync(p))
  if (found === undefined) throw new Error(`missing ${path}`)
  return found
}

describe("the controller's manifests", () => {
  it('are the registry, in rail order', () => {
    const want = `${JSON.stringify(MODULES, null, 2)}\n`
    if (process.env.UPDATE_MODULES_MANIFEST === '1') {
      writeFileSync(fileURLToPath(new URL(`../../../../${FILE}`, import.meta.url)), want)
    }
    expect(readFileSync(enginePath(FILE), 'utf8')).toBe(want)
  })
})
