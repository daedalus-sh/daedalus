// The desktop app (agent/app). The page holds no key: it names an action, and
// the app's own side adds who this device is and sends it.
import type { ThisComputer } from './computer.ts'
import { keptBy, read, type Said, until } from './said.ts'
import type { Client } from './types.ts'

type Bridge = {
  core: {
    invoke<T>(command: string, args?: Record<string, unknown>): Promise<T>
    convertFileSrc(path: string, scheme: string): string
  }
}
/** Null where there is no app around the page. */
export function desktop(): Client | null {
  const bridge = (globalThis as { __TAURI__?: Bridge }).__TAURI__
  if (bridge === undefined) return null
  const { invoke, convertFileSrc } = bridge.core
  let host = ''
  const bootstrap = async (signal: AbortSignal) => {
    const said = await until(invoke<Said>('bootstrap'), signal)
    host = said.host ?? ''
    return read(said)
  }
  return {
    bootstrap,
    ask: async (question, signal) => read(await until(invoke<Said>('act', { question }), signal)),
    kept: keptBy(
      () => invoke('bootstrap', { kept: true }),
      (question) => invoke('act', { question, kept: true }),
    ),
    picture: (route) => convertFileSrc(route, 'box'),
    openWeb: (path) => void invoke('ask_computer', { what: { do: 'open_box', path } }),
    reachable: () =>
      bootstrap(AbortSignal.timeout(15_000)).then(
        (a) => a.status === 200,
        () => false,
      ),
    host: () => host,
    signOut: null,
    computer: {
      read: (after) => invoke<ThisComputer>('computer', { after }),
      ask: (what) => invoke<string | null>('ask_computer', { what }),
      join: (text, tunnel) => invoke<string | null>('join', { text, tunnel }),
    },
    phone: null,
  }
}
