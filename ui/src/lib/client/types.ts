import type { Computer } from './computer.ts'
import type { Phone } from './phone.ts'

// The one way a screen talks to what is outside it. A browser answers over
// its session (browser.ts), the desktop app and the iPhone app over the device
// they run on (desktop.ts, phone.ts).

/** One action, by name: the controller holds the list and checks every one. */
export type Question = {
  id: string
  version: number
  requestId: string
  revision: string
  input: unknown
}

/**
 * Why there is no answer: no network here; a network the way home does not
 * work from; a home that answers on its own Wi-Fi alone; the way works and the server is silent; or this device was
 * removed. An app's own side finds out which (ios/, Core/Trouble.swift).
 */
export type Trouble = 'offline' | 'tunnel' | 'wifi' | 'server' | 'removed'

/**
 * `body` is the JSON that came, undefined when it was something else.
 * `status` is 0 when nothing came: `trouble` is then why, and without it that
 * says nothing (the app was out of sight).
 */
export type Answer = {
  status: number
  body: unknown
  trouble?: Trouble
  /** When a kept answer was given, in milliseconds. */
  asOf?: number
}

/** What an app kept of the last answers. It asks nobody. */
export type KeptAnswers = {
  bootstrap(): Promise<Answer | null>
  ask(question: Question): Promise<Answer | null>
}

export type Client = {
  /** Who asks, and what they may ask for. */
  bootstrap(signal: AbortSignal): Promise<Answer>
  ask(question: Question, signal: AbortSignal): Promise<Answer>
  /** Null in a browser, which keeps nothing. */
  kept: KeptAnswers | null
  /** Where a picture of the box's is read from, `app-icon/iris`. */
  picture(route: string): string
  /** A page of the box, in a browser that is signed in. */
  openWeb(path: string): void
  /** Whether the box answers at all. */
  reachable(): Promise<boolean>
  /** The name the box is reached at from here. */
  host(): string
  /** Where signing out leads; null where there is no session to end. */
  signOut: string | null
  /** The computer the app runs on; null anywhere else. */
  computer: Computer | null
  /** The iPhone or iPad the app runs on; null anywhere else. */
  phone: Phone | null
}
