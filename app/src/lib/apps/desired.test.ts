import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import { managedRegistry, type PublicClientSettings } from './desired'

// The controller's own export (agent/deploy/fixtures/desired.json): the bytes
// an Apply commits. Node only checks them now.
const text = readFileSync(
  new URL('../../../../agent/deploy/fixtures/desired.json', import.meta.url),
  'utf8',
)

describe('managed registry', () => {
  it('accepts the Rust bytes', () => {
    expect(managedRegistry(text)).toBe(true)
  })

  it('only accepts a credential-shaped variable the host approved, at its exact value', () => {
    const file = text.replace('"key": "COLOR"', '"key": "CLIENT_TOKEN"')
    expect(file).not.toBe(text)
    const pin = createHash('sha256').update('blue').digest('hex')
    const policy = { demo: { CLIENT_TOKEN: pin } }
    expect(managedRegistry(file, policy)).toBe(true)
    const denied: PublicClientSettings[] = [
      {},
      { other: { CLIENT_TOKEN: pin } },
      { demo: { OTHER_TOKEN: pin } },
      { demo: { CLIENT_TOKEN: '*' } },
    ]
    for (const wrong of denied) expect(() => managedRegistry(file, wrong)).toThrow()
    expect(() => managedRegistry(file.replace('"blue"', '"blue "'), policy)).toThrow()
  })

  it('refuses damaged files and invalid build settings', () => {
    expect(() => managedRegistry('{')).toThrow()
    expect(() => managedRegistry(text.replace('"version":1', '"version":2'))).toThrow()
    expect(() => managedRegistry(text.replace('"stage":', '"stage":"off","stage":'))).toThrow()
    expect(() =>
      managedRegistry(
        text.replace('"railpackEnv": {', '"railpackEnv": {"RAILPACK_COMMAND": "bad",'),
      ),
    ).toThrow()
  })
})
