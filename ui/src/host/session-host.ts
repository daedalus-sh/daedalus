import type { Tone } from '../lib/tone'

// The session host (session-host/, nix/stacks/daedalus/session-host.nix): the
// box's own process that holds santree's terminals, which a machine reaches
// through its agent once its policy turns santree on. The controller reads its
// status file and writes its allow-list; the page reads the one through
// `santree.status` and restarts it through the root helper's
// `session-host-restart`, the only way a new build takes over. The restart
// ends every live terminal, so the page says how many before it asks.

/** The session host as Devices › Add and manage draws it: one line and the restart's confirm. */
export type SessionHostLine = {
  chip: string
  tone: Tone
  /** The running build; null without a status file. */
  version: string | null
  /** Values after it: the live terminals and the machines connected. */
  facts: string[]
  /** A newer build is installed; the restart applies it. */
  restartPending: boolean
  /** What the confirm step says before a restart. */
  confirm: string
  /** Why the controller cannot read the host or write its allow-list, when it cannot. */
  error: string | null
}
