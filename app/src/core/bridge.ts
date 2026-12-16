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
type MetricInputs = 'daily' | 'summary' | 'both' | 'history' | 'current' | 'general'
const metricInputs = new AsyncLocalStorage<MetricInputs>()
export const withMetricInputs = <T>(selection: MetricInputs, run: () => T): T =>
  metricInputs.run(selection, run)
const hasInput = (a: MetricInputs, b: MetricInputs) =>
  metricInputs.getStore() === a || metricInputs.getStore() === b
export const controllerDaily = () => hasInput('daily', 'both')
export const controllerSummary = () => hasInput('summary', 'both')
export const controllerHistory = () => hasInput('history', 'general')
export const controllerCurrent = () => hasInput('current', 'general')
