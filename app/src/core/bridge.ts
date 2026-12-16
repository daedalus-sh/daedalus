// This flag belongs to the async call tree entered by the Unix listener.
// It is never taken from a header, a cookie or a browser request.
import { AsyncLocalStorage } from 'node:async_hooks'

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
    ((method === 'GET' && path === '/api/controller/bootstrap') ||
      (method === 'POST' &&
        path.startsWith('/api/controller/') &&
        publicOperation(path.slice('/api/controller/'.length))))
  )
}

// Request-local handoff. Parallel tabs must never borrow this choice.
// Each prefix is bound to exactly one tab. An unprefixed nonce is the
// original daily input and remains valid only on Proxy.
const selections = [
  ['', 'proxy', 'daily'],
  ['summary-', 'proxy', 'summary'],
  ['both-', 'proxy', 'both'],
  ['history-', 'general', 'history'],
  ['current-', 'general', 'current'],
  ['general-', 'general', 'general'],
  ['outbound-', 'outbound', 'outbound'],
  ['intercept-', 'intercept', 'intercept'],
  ['inbound-', 'wireguard', 'inbound'],
] as const
type MetricInputs = (typeof selections)[number][2]
export function metricSelection(challenge: string, tab: unknown) {
  if (!/^[a-f0-9]{32}$/.test(challenge.slice(-32))) return undefined
  const prefix = challenge.slice(0, -32)
  return selections.find(([key, owner]) => key === prefix && owner === tab)?.[2]
}
const metricInputs = new AsyncLocalStorage<MetricInputs>()
export const withMetricInputs = <T>(selection: MetricInputs, run: () => T): T =>
  metricInputs.run(selection, run)
const hasInput = (a: MetricInputs, b: MetricInputs) =>
  metricInputs.getStore() === a || metricInputs.getStore() === b
export const controllerDaily = () => hasInput('daily', 'both')
export const controllerSummary = () => hasInput('summary', 'both')
export const controllerHistory = () => hasInput('history', 'general')
export const controllerOutbound = () => metricInputs.getStore() === 'outbound'
export const controllerIntercept = () => metricInputs.getStore() === 'intercept'
export const controllerInbound = () => metricInputs.getStore() === 'inbound'
export const controllerCurrent = () => hasInput('current', 'general')
