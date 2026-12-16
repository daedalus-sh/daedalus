import { AsyncLocalStorage } from 'node:async_hooks'
import { isRecord } from '../lib/is-record'
import type { ModuleManifest } from '../lib/modules/manifest'

type Specs = readonly Pick<ModuleManifest, 'id' | 'tabs'>[]
const capture = new AsyncLocalStorage<{ specs?: Specs }>()

// Capture only the active manifests passed by the real validated handler.
// The ordinary result still carries the independent provider badge.
export function captureStatus(specs: Specs) {
  const request = capture.getStore()
  if (!request) return false
  if (request.specs) throw new Error('duplicate status selection')
  request.specs = specs
  return true
}
export function selectStatus(id: string, input: unknown, challenge: string) {
  if (
    id === 'shell.rail_badges' &&
    (input === null || input === undefined) &&
    /^rail-[0-9a-f]{32}$/.test(challenge)
  )
    return 'rail-'
  if (
    id === 'tab_status.tab_status' &&
    isRecord(input) &&
    Object.keys(input).length === 1 &&
    typeof input.module === 'string' &&
    /^dots-[0-9a-f]{32}$/.test(challenge)
  )
    return 'dots-'
  return null
}
export async function withStatusInputs(kind: 'rail-' | 'dots-', call: () => Promise<unknown>) {
  const request: { specs?: Specs } = {}
  const produced = await capture.run(request, call)
  if (!request.specs) throw new Error('missing status selection')
  const modules = request.specs.map((m) => ({
    id: m.id,
    tabs: m.tabs.map((t) => ({
      id: t.id,
      label: t.label,
      off: t.off === true,
      health: t.health,
      probes: t.probes ?? (t.probe === undefined ? [] : [t.probe]),
    })),
  }))
  const vpn = modules.some((m) => m.tabs.some((t) => t.health === 'vpn-egress'))
    ? await tunnels()
    : []
  return { kind, modules, vpn, produced }
}
async function tunnels() {
  const { publishingFacts } = await import('../host/contract/domains/publishing')
  return (await publishingFacts()).vpnEgress.map(({ job, exporter, container }) => ({
    job,
    exporter,
    container,
  }))
}
