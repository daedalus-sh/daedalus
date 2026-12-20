// Holds the panel's catalogue (lib/mcp.ts) to the controller's tool contract.
// The tools are served by the controller since 6.9.5; this list is what
// Settings › Developer says a token can reach, so it must name the same tools
// with the same scope: `read` exactly when the contract says readOnlyHint.
import { existsSync, readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { MCP_TOOLS } from './mcp'

function enginePath(path: string): string {
  const found = [
    fileURLToPath(new URL(`../../../${path}`, import.meta.url)),
    `/engine/${path}`,
  ].find((p) => existsSync(p))
  if (found === undefined) throw new Error(`missing ${path}`)
  return found
}

type Tool = { name: string; annotations?: { readOnlyHint?: boolean } }
const CONTRACT = JSON.parse(
  readFileSync(enginePath('agent/controller-core/catalog/mcp-tools.json'), 'utf8'),
) as Record<string, Tool[]>

describe('the panel catalogue', () => {
  it('names the tools the controller serves at /mcp, with their scope', () => {
    const served = (CONTRACT['/mcp'] ?? []).map((t) => [
      t.name,
      t.annotations?.readOnlyHint === true ? 'read' : 'write',
    ])
    const listed = MCP_TOOLS.map((t) => [t.name, t.scope])
    expect(served.length).toBeGreaterThan(0)
    expect([...listed].sort()).toEqual([...served].sort())
  })
})
