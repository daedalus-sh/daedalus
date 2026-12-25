// The pure half of switching a module: the shape a page draws, and the
// reasons the structural ones stay on. Client-safe on purpose — the settings
// tab and the service dialog import from here; the reads and the writes are
// in core/site/switches.ts, which needs the machine.

/** One published hostname as the operator may move it: null keeps the host's word. */
export type WebOverride = { label: string | null; public: boolean | null }

/**
 * One hostname a module publishes, as the running system has it and as the
 * document would move it. `name` is `fleet.webApps.<name>`, which is what
 * the document keys on; `label` is the one label under the base domain,
 * which is all the operator may edit.
 */
export type ModuleWeb = {
  name: string
  /** As built: the hostname, its label, and whether the tunnel carries it. */
  hostname: string
  label: string
  public: boolean
  aliases: string[]
  /** The document's word, committed and as the next Apply would build it. */
  committed: WebOverride
  desired: WebOverride
}

export type ModuleSwitch = {
  id: string
  /** As the running system was built. */
  running: boolean
  /** As the next Apply would build it: the document's word, else the running one. */
  desired: boolean
  /** The document names it — a switch the operator moved. */
  switched: boolean
  structural: boolean
  /** Why a structural module stays on, as the module that made it so says (fleet.structuralWhy). */
  why?: string | undefined
  containers: string[]
  /** Every hostname the module publishes, aliases included, as built. */
  hostnames: string[]
  /** The same hostnames, one entry per webApp, with what the operator moved. */
  web: ModuleWeb[]
  /** Where it opens on the home's computers and phones, for one that Daedalus itself opens. */
  opens?: string | undefined
}

/** What the next Apply would publish for one entry: the moved label, else the built one. */
export function webLabelAfter(w: ModuleWeb): string {
  return w.desired.label ?? w.label
}

/** Whether the tunnel would carry it after the next Apply. */
export function webPublicAfter(w: ModuleWeb): boolean {
  return w.desired.public ?? w.public
}

/** Why a structural module stays on: its own sentence, or the one for a module with none. */
export function structuralWhy(m: Pick<ModuleSwitch, 'why'>): string {
  return m.why ?? 'your home cannot do without it'
}

/** One account on a game server's roster (core/site/file.ts `SitePlayer`). */
export type RosterPlayer = { name: string; uuid: string; op: boolean }
