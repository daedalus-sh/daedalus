// The iPhone app (ios/). The page holds no key: it names an action to the
// app's own side, which adds who this device is and sends it. One message is
// one text, read whole there (Core/PageDoor.swift).
import { read, type Said, until } from './said.ts'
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
  watch: { name: string; battery: number | null } | null
  box: string
  /** The link's own word for how it stands (agent/core), null before it starts. */
  link: string | null
  /** Seconds since the tunnel last heard from the box. */
  handshake: number | null
  error: string | null
}

export type Phone = {
  read(): Promise<ThisPhone>
  /** Lets the page reach the screen's edges, and keeps it at its own size. */
  fit(): void
}

type Message =
  | { do: 'bootstrap' }
  | { do: 'act'; question: Question }
  | { do: 'device' }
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
      fit: () =>
        document
          .querySelector('meta[name="viewport"]')
          ?.setAttribute(
            'content',
            'width=device-width, initial-scale=1, maximum-scale=1, viewport-fit=cover',
          ),
    },
  }
}
