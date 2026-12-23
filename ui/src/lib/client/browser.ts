// The browser: its session cookie, which never enters JavaScript, and the
// controller's own origin.
import { readCapped } from '../read-capped.ts'
import { ControllerError } from './error.ts'
import type { Answer, Client } from './types.ts'

const defaults = {
  credentials: 'same-origin',
  mode: 'same-origin',
  cache: 'no-store',
  redirect: 'error',
} as const

async function answer(response: Response, limit: number): Promise<Answer> {
  const { status, ok } = response
  if (response.headers.get('content-type')?.split(';')[0] !== 'application/json')
    return { status, body: undefined }
  // A failure is one short sentence; anything longer is not the controller's.
  const bytes = await readCapped(response.body, ok ? limit : 1024)
  if (!bytes) {
    if (ok) throw new ControllerError('invalid')
    return { status, body: undefined }
  }
  try {
    return { status, body: JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes)) }
  } catch {
    return { status, body: undefined }
  }
}

export const browser: Client = {
  async bootstrap(signal) {
    const response = await fetch('/operations/bootstrap', { ...defaults, signal })
    const said = await answer(response, 64 * 1024)
    if (typeof document !== 'undefined')
      document.documentElement.toggleAttribute(
        'data-log-viewer',
        response.headers.get('x-log-viewer') === '1',
      )
    return said
  },
  async ask(question, signal) {
    const response = await fetch(`/operations/${question.id}`, {
      ...defaults,
      method: 'POST',
      signal,
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(question),
    })
    return answer(response, 8 * 1024 * 1024)
  },
  kept: null,
  picture: (route) => `/api/${route}`,
  openWeb: (path) => window.location.assign(path),
  reachable: async () => {
    const r = await fetch('/api/healthz', { cache: 'no-store' }).catch(() => null)
    return r?.ok === true
  },
  host: () => window.location.hostname,
  signOut: '/api/auth/end',
  computer: null,
  phone: null,
}
