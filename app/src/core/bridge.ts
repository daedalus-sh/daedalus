// This flag belongs to the async call tree entered by the Unix listener.
// It is never taken from a header, a cookie or a browser request.
import { AsyncLocalStorage } from 'node:async_hooks'
import { isAccessWindow } from '../lib/access-window'
import { isAppName } from '../lib/hostname'
import { isRecord } from '../lib/is-record'

const bridge = new AsyncLocalStorage<boolean>()
export const onControllerSocket = () => bridge.getStore() === true
export const runOnControllerSocket = <T>(run: () => T): T => bridge.run(true, run)
export function publicOperation(id: string) {
  return [
    'identity.login',
    'identity.logout',
    'identity.setup',
    'identity.session',
    'shell.login_shell',
  ].includes(id)
}
export function openControllerRequest(path: string, method: string) {
  return (
    onControllerSocket() &&
    ((method === 'GET' &&
      (path === '/api/controller/bootstrap' ||
        // The controller's one carry of its preferences (6.5.6).
        path === '/api/controller/preferences' ||
        // The controller's own read for its Apply (host/apply-inputs.ts).
        path === '/api/controller/apply-inputs')) ||
      (method === 'POST' &&
        // A machine decision's step the controller hands back
        // (host/machine-steps.ts), under the grant it already checked.
        (path === '/api/controller/machine-step' ||
          path === '/api/controller/apply-inputs' ||
          (path.startsWith('/api/controller/') &&
            publicOperation(path.slice('/api/controller/'.length))))))
  )
}

// Request-local handoff. Parallel tabs must never borrow this choice.
// Each prefix is bound to exactly one tab. An unprefixed nonce is the
// original daily input and remains valid only on Proxy.
const selections = [
  ['network', '', 'proxy', 'daily'],
  ['network', 'summary-', 'proxy', 'summary'],
  ['network', 'both-', 'proxy', 'both'],
  ['network', 'history-', 'general', 'history'],
  ['network', 'current-', 'general', 'current'],
  ['network', 'general-', 'general', 'general'],
  ['network', 'outbound-', 'outbound', 'outbound'],
  ['network', 'intercept-', 'intercept', 'intercept'],
  ['network', 'inbound-', 'wireguard', 'inbound'],
  ['network', 'inbound-complete-', 'wireguard', 'inbound-complete'],
  ['network', 'ddns-logs-', 'wireguard', 'ddns-logs'],
  ['database', 'postgres-', 'postgres', 'postgres'],
  ['system', 'build-', 'build', 'build'],
  ['communications', 'matrix-', 'matrix', 'matrix'],
  ['communications', 'relay-logs-', 'relay', 'relay-logs'],
  ['monitoring', 'alert-mail-', 'alerts', 'alert-mail'],
  ['system', 'remote-events-', 'claude', 'remote-events'],
  ['communications', 'proton-logs-', 'proton', 'proton-logs'],
  ['communications', 'proton-complete-', 'proton', 'proton-complete'],
  ['communications', 'proton-', 'proton', 'proton'],
  ['monitoring', 'monitor-metrics-', 'metrics', 'monitor-metrics'],
  ['monitoring', 'monitor-targets-', 'metrics', 'monitor-targets'],
  ['monitoring', 'monitor-metrics-targets-', 'metrics', 'monitor-metrics-targets'],
  ['monitoring', 'monitor-logs-', 'logs', 'monitor-logs'],
  ['monitoring', 'loki-stats-', 'logs', 'loki-stats'],
  ['monitoring', 'monitor-complete-', 'logs', 'monitor-complete'],
  ['monitoring', 'monitor-probes-', 'probes', 'monitor-probes'],
  ['gaming', 'minecraft-', 'minecraft', 'minecraft'],
  ['gaming', 'minecraft-complete-', 'minecraft', 'minecraft-complete'],
  ['gaming', 'minecraft-logs-', 'minecraft', 'minecraft-logs'],
  ['gaming', 'factorio-', 'factorio', 'factorio'],
  ['gaming', 'factorio-complete-', 'factorio', 'factorio-complete'],
  ['gaming', 'factorio-logs-', 'factorio', 'factorio-logs'],
  ['media', 'media-cleanup-', 'cleanup', 'media-cleanup'],
  ['media', 'media-wanted-', 'wanted', 'media-wanted'],
  ['media', 'downloaders-', 'downloaders', 'downloaders'],
  ['ai', 'gateway-', 'gateway', 'gateway'],
  ['ai', 'hermes-agent-', 'hermes-agent', 'hermes-agent'],
  ['media', 'jellyfin-', 'jellyfin', 'jellyfin'],
  ['media', 'calibre-', 'calibre', 'calibre'],
  ['home', 'photos-', 'photos', 'photos'],
  ['system', 'host-', 'host', 'host'],
  ['system', 'memory-', 'memory', 'memory'],
  ['system', 'disks-', 'disks', 'disks'],
  ['database', 'garage-', 'garage', 'garage'],
] as const
export function directMetricSelection(id: string, input: unknown, challenge: string) {
  if (
    id === 'machine.report' &&
    isRecord(input) &&
    typeof input.id === 'string' &&
    /^[0-9a-f]{16}$/.test(input.id) &&
    Object.entries(input).every(
      ([key, v]) =>
        key === 'id' ||
        (['board', 'browsers', 'macos', 'ios'].includes(key) && typeof v === 'boolean'),
    ) &&
    /^node-cpu-[0-9a-f]{32}$/.test(challenge)
  )
    return 'node-cpu'
  if (
    id === 'apps.list' &&
    (input === undefined || input === null) &&
    /^apps-list-[0-9a-f]{32}$/.test(challenge)
  )
    return 'apps-list'
  if (
    id === 'apps.get' &&
    isRecord(input) &&
    Object.keys(input).length === 1 &&
    isAppName(input.name) &&
    /^apps-get-[0-9a-f]{32}$/.test(challenge)
  )
    return 'apps-get'
  if (
    id === 'registry.app_tab' &&
    isRecord(input) &&
    Object.keys(input).length === 3 &&
    isAccessWindow(input.accessWindow) &&
    isAppName(input.name)
  ) {
    if (input.tab === 'overview' && /^app-volume-[0-9a-f]{32}$/.test(challenge)) return 'app-volume'
    if (input.tab === 'overview' && /^app-complete-[0-9a-f]{32}$/.test(challenge))
      return 'app-complete'
    if (input.tab === 'deployments' && /^app-activity-[0-9a-f]{32}$/.test(challenge))
      return 'app-activity'
    if (input.tab === 'access' && /^app-access-[0-9a-f]{32}$/.test(challenge)) return 'app-access'
    if (input.tab === 'vpn' && /^app-vpn-[0-9a-f]{32}$/.test(challenge)) return 'app-vpn'
    if (input.tab === 'overview' && /^app-overview-[0-9a-f]{32}$/.test(challenge))
      return 'app-overview'
    if (input.tab === 'database' && /^app-database-[0-9a-f]{32}$/.test(challenge))
      return 'app-database'
  }
  if (input !== null && input !== undefined) return undefined
  if (id === 'settings.integration_status' && /^settings-mail-[0-9a-f]{32}$/.test(challenge))
    return 'settings-mail'
  if (id === 'builds.builder_tab' && /^builder-rejected-[0-9a-f]{32}$/.test(challenge))
    return 'builder-rejected'
  if (id === 'registry.images_tab' && /^registry-images-[0-9a-f]{32}$/.test(challenge))
    return 'registry-images'
  if (id === 'registry.packages_tab' && /^registry-packages-[0-9a-f]{32}$/.test(challenge))
    return 'registry-packages'
  // A registry tab whose metrics are not the controller's, while some of its
  // other inputs are (`directTabs`).
  if (Object.hasOwn(directTabs, id) && /^inputs-[0-9a-f]{32}$/.test(challenge)) return 'inputs'
  return undefined
}
/**
 * The direct operations whose reply is one tab, as `tabInputs` names it: the
 * controller fills their inputs as a `tab.read`'s (agent `inputs::direct_tab`).
 */
export const directTabs: Record<string, { module: string; tab: string }> = {
  'registry.images_tab': { module: 'registry', tab: 'images' },
  'registry.packages_tab': { module: 'registry', tab: 'packages' },
}
type MetricInputs =
  | (typeof selections)[number][3]
  | NonNullable<ReturnType<typeof directMetricSelection>>
  | 'inputs'
export function metricSelection(challenge: string, module: unknown, tab: unknown) {
  if (!/^[a-f0-9]{32}$/.test(challenge.slice(-32))) return undefined
  const prefix = challenge.slice(0, -32)
  // Only the inputs `x-controller-inputs` names: dispatch.ts requires it.
  if (prefix === 'inputs-') return 'inputs'
  return selections.find(
    ([scope, key, owner]) => scope === module && key === prefix && owner === tab,
  )?.[3]
}
const metricInputs = new AsyncLocalStorage<MetricInputs>()
export const withMetricInputs = <T>(selection: MetricInputs, run: () => T): T =>
  metricInputs.run(selection, run)
const hasInput = (a: MetricInputs, b: MetricInputs) =>
  metricInputs.getStore() === a || metricInputs.getStore() === b
export const controllerDaily = () => hasInput('daily', 'both')
export const controllerSummary = () => hasInput('summary', 'both')
export const controllerHistory = () => hasInput('history', 'general')
export const controllerCurrent = () => hasInput('current', 'general')
export const controllerMetric = () => metricInputs.getStore()

// A tab's other inputs (agent/src/service/web/daily/inputs.rs), each its own
// id in site/dispatch.json: the controller names those it fills in
// `x-controller-inputs`, beside a challenge. Each id belongs to one tab.
export const tabInputs: Record<string, readonly [string, string]> = {
  'actions.minutes.github': ['actions', 'minutes'],
  'actions.runs.github': ['actions', 'runs'],
  'actions.workflows.github': ['actions', 'workflows'],
  'ai.consumers.feeds': ['ai', 'consumers'],
  'ai.consumers.n8n': ['ai', 'consumers'],
  'ai.consumers.open-webui': ['ai', 'consumers'],
  'ai.gateway.feeds': ['ai', 'gateway'],
  'ai.gateway.ledger': ['ai', 'gateway'],
  'ai.gateway.routes': ['ai', 'gateway'],
  'ai.gateway.searxng.loki': ['ai', 'gateway'],
  'ai.hermes-agent.feeds': ['ai', 'hermes-agent'],
  'ai.hermes-agent.gateway': ['ai', 'hermes-agent'],
  'ai.providers.feeds': ['ai', 'providers'],
  'ai.providers.routing': ['ai', 'providers'],
  'communications.matrix.feeds': ['communications', 'matrix'],
  'communications.proton.feeds': ['communications', 'proton'],
  'communications.relay.grafana': ['communications', 'relay'],
  'database.garage.console': ['database', 'garage'],
  'database.garage.version': ['database', 'garage'],
  'database.postgres.mcp': ['database', 'postgres'],
  'database.postgres.version': ['database', 'postgres'],
  'gaming.factorio.feeds': ['gaming', 'factorio'],
  'gaming.minecraft.feeds': ['gaming', 'minecraft'],
  'gaming.minecraft.profiles': ['gaming', 'minecraft'],
  'health.nutrition.feeds': ['health', 'nutrition'],
  'health.pantry.feeds': ['health', 'pantry'],
  'health.pantry.grocy': ['health', 'pantry'],
  'health.record.feeds': ['health', 'record'],
  'health.record.rag': ['health', 'record'],
  'health.training.feeds': ['health', 'training'],
  'home.files.nextcloud': ['home', 'files'],
  'home.finance.feeds': ['home', 'finance'],
  'home.house.assistant': ['home', 'house'],
  'home.photos.immich': ['home', 'photos'],
  'home.signin.feeds': ['home', 'signin'],
  'home.signin.idp': ['home', 'signin'],
  'home.tools.stirling': ['home', 'tools'],
  'media.calibre.feeds': ['media', 'calibre'],
  'media.calibre.stats': ['media', 'calibre'],
  'media.cleanup.feeds': ['media', 'cleanup'],
  'media.downloaders.feeds': ['media', 'downloaders'],
  'media.downloaders.metube': ['media', 'downloaders'],
  'media.downloaders.nzbget': ['media', 'downloaders'],
  'media.downloaders.qbittorrent': ['media', 'downloaders'],
  'media.downloaders.shelfmark': ['media', 'downloaders'],
  'media.downloaders.vpn': ['media', 'downloaders'],
  'media.indexer.feeds': ['media', 'indexer'],
  'media.indexer.prowlarr': ['media', 'indexer'],
  'media.jellyfin.server': ['media', 'jellyfin'],
  'media.ryot.feeds': ['media', 'ryot'],
  'media.wanted.bazarr': ['media', 'wanted'],
  'media.wanted.feeds': ['media', 'wanted'],
  'media.wanted.radarr': ['media', 'wanted'],
  'media.wanted.seerr': ['media', 'wanted'],
  'media.wanted.sonarr': ['media', 'wanted'],
  'monitoring.alerts.grafana': ['monitoring', 'alerts'],
  'monitoring.alerts.mcp': ['monitoring', 'alerts'],
  'monitoring.jobs.checks': ['monitoring', 'jobs'],
  'monitoring.jobs.version': ['monitoring', 'jobs'],
  'monitoring.logs.alloy': ['monitoring', 'logs'],
  'monitoring.logs.build.loki': ['monitoring', 'logs'],
  'monitoring.metrics.version': ['monitoring', 'metrics'],
  'monitoring.probes.version': ['monitoring', 'probes'],
  'network.dhcp.counters': ['network', 'dhcp'],
  'network.dhcp.devices': ['network', 'dhcp'],
  'network.dns.blocking': ['network', 'dns'],
  'network.dns.cache': ['network', 'dns'],
  'network.dns.dnssec': ['network', 'dns'],
  'network.dns.feeds': ['network', 'dns'],
  'network.dns.ftl': ['network', 'dns'],
  'network.dns.history': ['network', 'dns'],
  'network.dns.records': ['network', 'dns'],
  'network.dns.registration': ['network', 'dns'],
  'network.dns.served': ['network', 'dns'],
  'network.dns.store': ['network', 'dns'],
  'network.dns.summary': ['network', 'dns'],
  'network.dns.types': ['network', 'dns'],
  'network.dns.upstreams': ['network', 'dns'],
  'network.dns.zone': ['network', 'dns'],
  'network.general.clients': ['network', 'general'],
  'network.general.domains': ['network', 'general'],
  'network.general.router': ['network', 'general'],
  'network.general.routers': ['network', 'general'],
  'network.general.wan': ['network', 'general'],
  'network.intercept.feeds': ['network', 'intercept'],
  'network.intercept.state': ['network', 'intercept'],
  'network.outbound.exits': ['network', 'outbound'],
  'network.outbound.feeds': ['network', 'outbound'],
  'network.outbound.gluetun.loki': ['network', 'outbound'],
  'network.proxy.routes': ['network', 'proxy'],
  'network.proxy.traefik': ['network', 'proxy'],
  'network.wireguard.feeds': ['network', 'wireguard'],
  'network.wireguard.ingress': ['network', 'wireguard'],
  'network.wireguard.resolved': ['network', 'wireguard'],
  'network.wireguard.tunnel': ['network', 'wireguard'],
  'registry.images.catalog': ['registry', 'images'],
  'registry.images.version': ['registry', 'images'],
  'registry.packages.stats': ['registry', 'packages'],
  'registry.packages.version': ['registry', 'packages'],
  'system.board.feeds': ['system', 'board'],
  'system.claude.feeds': ['system', 'claude'],
  'system.shotter.feeds': ['system', 'shotter'],
  'system.t3code.feeds': ['system', 't3code'],
}
/** The ids a header names for this tab, or undefined if any is not one. */
export function tabInputSelection(header: string, module: unknown, tab: unknown) {
  const ids = header.split(',')
  if (ids.length === 0 || new Set(ids).size !== ids.length) return undefined
  for (const id of ids) {
    const owner = Object.hasOwn(tabInputs, id) ? tabInputs[id] : undefined
    if (owner === undefined || owner[0] !== module || owner[1] !== tab) return undefined
  }
  return new Set(ids)
}
const inputs = new AsyncLocalStorage<ReadonlySet<string>>()
export const withTabInputs = <T>(ids: ReadonlySet<string>, run: () => T): T => inputs.run(ids, run)
/** The controller fills this input: leave it at its failed-read value. */
export const controllerInput = (id: string) => inputs.getStore()?.has(id) === true

/**
 * Fields a loader leaves for the controller: the markers its reader looks for
 * (`metricsState: 'pending'`) and the private join keys it strips
 * (`metricsJob`). Typed as nothing, because the screen never sees them as
 * written: the controller fills or removes each before the reply leaves.
 */
export const controllerFills = (marks: Record<string, unknown>): object => marks
