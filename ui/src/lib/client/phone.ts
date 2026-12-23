// The iPhone app (ios/). The page holds no key: it names an action to the
// app's own side, which adds who this device is and sends it. One message is
// one text, read whole there (Core/PageDoor.swift).
import { keptBy, read, type Said, until } from './said.ts'
import type { Client, Question } from './types.ts'

/** The device the app runs on, as the app reads it, without the box. */
export type ThisPhone = {
  name: string
  model: string
  os: string
  app: string
  memory: number
  storage: { total: number; free: number } | null
  battery: { percent: number; charging: boolean | null; lowPower: boolean } | null
  /** `at`: when the watch last reported, in milliseconds. */
  watch: { name: string; battery: number | null; at: number | null } | null
  /** The server's name. */
  box: string
  /** This device's own id there. */
  node: string | null
  /** The link's own word for how it stands (agent/core), null before it starts. */
  link: string | null
  /** Where the tunnel goes, and this device's address in it. */
  endpoint: string | null
  address: string | null
  /** Seconds since the tunnel last heard from the server. */
  handshake: number | null
  error: string | null
  /** Reports sent while the app is closed: allowed in iOS, and the last one. */
  background: { allowed: boolean; at: number | null }
}

export type Phone = {
  read(): Promise<ThisPhone>
  /** Lets the page reach the screen's edges, at the text size set in iOS. */
  fit(): void
  /** Bring the way home up again from nothing. */
  repair(): Promise<unknown>
  /** The app asks the person, and then forgets the server. */
  unpair(): Promise<unknown>
  /** A tap in the hand for an action that finished. */
  tap(kind: 'done' | 'failed'): void
}

type Message =
  | { do: 'bootstrap'; kept?: true }
  | { do: 'act'; question: Question; kept?: true }
  | { do: 'device' | 'repair' | 'unpair' }
  | { do: 'haptic'; kind: 'done' | 'failed' }
  | { do: 'open_box'; path: string }
type Handler = { postMessage(text: string): Promise<unknown> }

/** Null where there is no app around the page. */
export function phone(): Client | null {
  const { webkit } = globalThis as { webkit?: { messageHandlers?: { daedalus?: Handler } } }
  const handler = webkit?.messageHandlers?.daedalus
  if (handler === undefined) return null
  const say = <T>(m: Message) => handler.postMessage(JSON.stringify(m)) as Promise<T>
  let host = ''
  const bootstrap = async (signal: AbortSignal) => {
    const said = await until(say<Said>({ do: 'bootstrap' }), signal)
    host = said.host ?? ''
    return read(said)
  }
  return {
    bootstrap,
    ask: async (question, signal) => read(await until(say<Said>({ do: 'act', question }), signal)),
    kept: keptBy(
      () => say({ do: 'bootstrap', kept: true }),
      (question) => say({ do: 'act', question, kept: true }),
    ),
    picture: (route) => `box://localhost/${route}`,
    openWeb: (path) => void say({ do: 'open_box', path }).catch(() => undefined),
    // Out of sight the app asks nothing, which says nothing about the box.
    reachable: async () =>
      document.hidden ||
      bootstrap(AbortSignal.timeout(15_000)).then(
        (a) => a.status === 200,
        () => document.hidden,
      ),
    host: () => host,
    signOut: null,
    computer: null,
    phone: {
      read: () => say<ThisPhone>({ do: 'device' }),
      fit,
      repair: () => say({ do: 'repair' }),
      unpair: () => say({ do: 'unpair' }),
      tap: (kind) => void say({ do: 'haptic', kind }).catch(() => undefined),
    },
  }
}

/** iOS's body text at its usual size, in CSS pixels. */
const BODY = 17

function fit() {
  document
    .querySelector('meta[name="viewport"]')
    ?.setAttribute(
      'content',
      'width=device-width, initial-scale=1, maximum-scale=1, viewport-fit=cover',
    )
  document.documentElement.dataset.app = 'phone'
  textSize()
  // It is changed in iOS's settings, with the app out of sight.
  document.addEventListener('visibilitychange', textSize)
}

/** Everything is sized in rem, so the root carries the person's text size. */
function textSize() {
  const probe = document.createElement('span')
  probe.style.font = '-apple-system-body'
  document.body.append(probe)
  const size = Number.parseFloat(getComputedStyle(probe).fontSize)
  probe.remove()
  const scale = Math.min(Math.max(size / BODY, 0.88), 1.6)
  document.documentElement.style.fontSize = Number.isFinite(scale) ? `${scale * 100}%` : ''
}
