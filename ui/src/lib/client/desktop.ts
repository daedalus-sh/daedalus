// The desktop app (agent/app). The page holds no key: it names an action, and
// the app's own side adds who this device is and sends it.
import type { RemovalPreview } from '../../host/controller/generated'
import type { ShownCode, ThisComputer } from './computer.ts'
import { keptBy, read, type Said, until } from './said.ts'
import type { Client } from './types.ts'

type Bridge = {
  core: {
    invoke<T>(command: string, args?: Record<string, unknown>): Promise<T>
    convertFileSrc(path: string, scheme: string): string
  }
}
/** The height the window is moved by, from its top. */
const ROW_PX = 48
const PRESSED =
  'a,button,input,textarea,select,label,summary,[role=button],[role=tab],[role=dialog],[role=menu],[contenteditable]'

/**
 * A Mac's window has no title bar of its own (agent/app/src/window.rs): its buttons stand in the
 * page's first row, and whatever of that row is not pressed moves the window, or zooms it.
 */
function firstRow(invoke: Bridge['core']['invoke']) {
  document.documentElement.dataset.lights = ''
  document.addEventListener('mousedown', (e) => {
    if (e.button !== 0 || e.clientY > ROW_PX) return
    if (e.target instanceof Element && e.target.closest(PRESSED) !== null) return
    e.preventDefault()
    void invoke(`plugin:window|${e.detail === 2 ? 'internal_toggle_maximize' : 'start_dragging'}`)
  })
}

/** Null where there is no app around the page. */
export function desktop(): Client | null {
  const bridge = (globalThis as { __TAURI__?: Bridge }).__TAURI__
  if (bridge === undefined) return null
  const { invoke, convertFileSrc } = bridge.core
  if (navigator.userAgent.includes('Mac OS X')) firstRow(invoke)
  let host = ''
  // The app's side knows its tunnel; that there is no network is seen from here.
  const heard = (said: Said): Said =>
    said.trouble && said.trouble !== 'removed' && navigator.onLine === false
      ? { ...said, trouble: 'offline' }
      : said
  const bootstrap = async (signal: AbortSignal) => {
    const said = await until(invoke<Said>('bootstrap'), signal)
    host = said.host ?? ''
    return read(heard(said))
  }
  return {
    bootstrap,
    ask: async (question, signal) =>
      read(heard(await until(invoke<Said>('act', { question }), signal))),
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
      report: () => invoke('report'),
      inventory: () => invoke('inventory'),
      ask: (what) => invoke<string | null>('ask_computer', { what }),
      removal: () => invoke<RemovalPreview>('removal'),
      code: (show) => invoke<ShownCode>('code', { show }),
      join: (text, tunnel) => invoke<string | null>('join', { text, tunnel }),
    },
    phone: null,
  }
}
