import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import { decodeRegistryFile } from '../../host/nix-manifest'
import type { AppRecord } from '../repo/apps'
import { exportRegistry, managedRegistry, type PublicClientSettings, renderExport } from './desired'
import { toRow } from './manifest-map'

const text = readFileSync(
  new URL('../../../../agent/deploy/fixtures/desired.json', import.meta.url),
  'utf8',
)
const demo = decodeRegistryFile(JSON.parse(text)).apps.demo
if (!demo) throw new Error('fixture lacks demo')
const row = {
  ...toRow({ ...demo, name: 'demo', managedInNix: false, operatorSecrets: false }),
  ...JSON.parse(text).apps.demo.build,
  id: 'row',
  githubRepoId: 123,
  envVars: demo.env,
  tasks: demo.tasks?.map(({ id, ...task }) => ({ ...task, taskId: id })),
} as AppRecord
const render = (records: AppRecord[]) => renderExport(exportRegistry(records, true), true)

describe('managed registry', () => {
  it('only exports the exact public browser setting approved outside the registry', () => {
    const pin = createHash('sha256').update('blue').digest('hex')
    const policy = { demo: { CLIENT_TOKEN: pin } }
    const app = {
      ...row,
      envVars: row.envVars.map((v, i) => (i === 0 ? { ...v, key: 'CLIENT_TOKEN' } : v)),
    }
    const file = renderExport(exportRegistry([app], true, policy), true)
    expect(managedRegistry(file, policy)).toBe(true)
    const denied: PublicClientSettings[] = [
      {},
      { other: { CLIENT_TOKEN: pin } },
      { demo: { OTHER_TOKEN: pin } },
      { demo: { CLIENT_TOKEN: '*' } },
    ]
    for (const wrong of denied) {
      expect(() => managedRegistry(file, wrong)).toThrow()
      expect(() => exportRegistry([app], true, wrong)).toThrow()
    }
    expect(() => managedRegistry(file.replace('blue', 'blue '), policy)).toThrow()
    expect(() =>
      exportRegistry(
        [{ ...app, envVars: app.envVars.map((v) => ({ ...v, value: `${v.value} ` })) }],
        true,
        policy,
      ),
    ).toThrow()
  })

  it('matches the Rust bytes and still feeds the applied manifest', () => {
    expect(managedRegistry(text)).toBe(true)
    expect(render([row, { ...row, name: 'control', managedInNix: true }])).toBe(text)
    expect(render([{ ...row, id: 'new', githubRepoId: 456 }])).toBe(text)
    expect(render([{ ...row, buildPublish: 'live' }])).not.toBe(text)
  })
  it('refuses duplicate IDs, credentials, invalid build settings and damaged files', () => {
    expect(() => render([row, row])).toThrow()
    expect(() =>
      render([{ ...row, envVars: row.envVars.map((e) => ({ ...e, key: 'API_TOKEN' })) }]),
    ).toThrow()
    expect(() => render([{ ...row, railpackEnv: { RAILPACK_COMMAND: 'bad' } }])).toThrow()
    expect(() => managedRegistry(text.replace('"version":1', '"version":2'))).toThrow()
    expect(() => managedRegistry(text.replace('"stage":', '"stage":"off","stage":'))).toThrow()
  })
})
