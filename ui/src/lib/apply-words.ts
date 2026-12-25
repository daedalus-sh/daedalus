import type { ApplyPlan } from '../host/pending-apply'
import { zoneName } from './timezones'

// The apply bar's words. The planner names what moved by its key in the record (`mail.alertTo`,
// `limitCpus`); a person reads "Mail alert to" and "CPU limit", with the old and the new value.

type Changed = ApplyPlan['changed']

/** One line of the bar: whose setting it is, which, and its values where they are plain. */
export type ChangeLine = { of: string; field: string; from?: string; to?: string }

const OF: Record<string, string> = {
  site: 'Settings',
  nodes: 'Computers',
  network: 'Network',
  modules: 'Apps',
}

const FIELD: Record<string, string> = {
  authIsolated: 'Private link to sign-in',
  authAllowedGroups: 'Who may sign in',
  authBypassRule: 'Open without sign-in',
  authHealthPath: 'Health address',
  authMode: 'Sign-in',
  'cloudflare.zoneId': 'Cloudflare zone',
  'commits.author': 'Commit author',
  deployEnable: 'Deploy on push',
  'developer.engineOverride': 'Daedalus built from its copy',
  env: 'Variables',
  'github.trustedAccounts': 'Trusted GitHub accounts',
  'identity.baseDomain': 'Domain',
  'identity.controlPlane': 'Address of Daedalus',
  'identity.controlPlanePrevious': 'Old address of Daedalus',
  'identity.timezone': 'Time zone',
  limitCpus: 'CPU limit',
  limitMemoryMb: 'Memory limit in MB',
  limitPids: 'Process limit',
  litellm: 'AI models',
  'mail.alertTo': 'Alerts go to',
  'mail.sender': 'Mail sender',
  'modules.enabled': 'Apps switched on',
  'modules.hiddenProjects': 'Hidden projects',
  'modules.players': 'Players',
  'modules.web': 'App addresses',
  'network.dailyResetAt': 'Router restart',
  'network.dnsUpstreams': 'DNS upstreams',
  'network.lanIp': 'Address at home',
  'network.wanHost': 'Address from outside',
  objectStorage: 'File storage',
  postgres: 'Database',
  prometheus: 'Metrics',
  sourceMode: 'Source',
  stage: 'Exposure',
}

const UPPER = new Set(['cpu', 'cpus', 'dhcp', 'dns', 'id', 'ip', 'lan', 'oidc', 'url', 'wan'])

/** `network.dhcp.leaseTime` as "DHCP lease time": the last two steps of a key no name was given. */
export function fieldLabel(key: string): string {
  // The planner's own words for a list or a refusal are a sentence already.
  if (key.includes(' ')) return key
  const named = FIELD[key]
  if (named !== undefined) return named
  const text = key
    .split('.')
    .slice(-2)
    .join(' ')
    .replace(/([a-z])([A-Z])/g, '$1 $2')
    .toLowerCase()
    .split(' ')
    .map((w) => (UPPER.has(w) ? w.toUpperCase() : w))
    .join(' ')
  return text.charAt(0).toUpperCase() + text.slice(1)
}

/** Every changed field as a line, in the plan's order. */
export function changeLines(changed: Changed): ChangeLine[] {
  return changed.flatMap((c) =>
    c.fields.map((key) => {
      const move = c.moves.find((m) => m.field === key)
      const said = (v: string | undefined) =>
        v !== undefined && key === 'identity.timezone' ? zoneName(v) : v
      return {
        of: OF[c.name] ?? c.name,
        field: fieldLabel(key),
        from: said(move?.from),
        to: said(move?.to),
      }
    }),
  )
}
