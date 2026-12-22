// This flag belongs to the async call tree entered by the Unix listener.
// It is never taken from a header, a cookie or a browser request.
import { AsyncLocalStorage } from 'node:async_hooks'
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
    ((method === 'GET' && path === '/api/controller/bootstrap') ||
      (method === 'POST' &&
        path.startsWith('/api/controller/') &&
        publicOperation(path.slice('/api/controller/'.length))))
  )
}

// Request-local handoff: which metrics the controller fills in this reply.
// Every operation that had one is the controller's own but the machine report.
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
  return undefined
}
type MetricInputs = NonNullable<ReturnType<typeof directMetricSelection>>
const metricInputs = new AsyncLocalStorage<MetricInputs>()
export const withMetricInputs = <T>(selection: MetricInputs, run: () => T): T =>
  metricInputs.run(selection, run)
export const controllerMetric = () => metricInputs.getStore()

const inputs = new AsyncLocalStorage<ReadonlySet<string>>()
/** Run a view of the native app under the inputs the controller named (host/view-inputs.ts). */
export const withTabInputs = <T>(ids: ReadonlySet<string>, run: () => T): T => inputs.run(ids, run)
/** The controller fills this input: leave it at its failed-read value. */
export const controllerInput = (id: string) => inputs.getStore()?.has(id) === true
