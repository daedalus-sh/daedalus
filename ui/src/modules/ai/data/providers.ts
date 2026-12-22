import type { PowerWanted } from '../../../host/controller/generated'
import type { ProviderDetail, ProviderManaged } from '../../../host/providers/read'
import type { ModelFigures, ProviderKind, ProviderModel } from '../../../lib/providers/kinds'

export type CatalogEntry = ProviderModel & {
  /** The name the gateway publishes it under, per the operator's policy. */
  alias: string
  /** Offered to the gateway: the provider is, the policy says so, and it is on disk. */
  offerable: boolean
  /** A route in the gateway already forwards to this id on this machine. */
  routed: string | null
  /** Resident at the provider right now, with what it says about the slot. */
  loaded: {
    device: string | null
    maxContext: number | null
    pinned: boolean
  } | null
  /** What it has managed at the provider, or null if it has not run there. */
  figures: ModelFigures | null
}

export type ProviderMachine = {
  /** 'box', or the node's id. */
  machine: string
  /** `<machine>:<kind>`: what identifies a row, a pill and the `?machine=` value. */
  id: string
  name: string
  os: string
  kind: ProviderKind
  kindName: string
  base: string
  /** Its own window for a browser (`FleetProvider.ui`); null when there is none to open. */
  ui: string | null
  offered: boolean
  reachable: boolean
  version: string | null
  error: string | null
  /** Whether this box may load and unload models here, or only read them. */
  manageable: boolean
  /** The machine has reported its providers; always true for the box. */
  reported: boolean
  /** What the agent found: running, or installed and silent; null with no report of it. */
  presence: {
    running: boolean
    version: string | null
  } | null
  models: CatalogEntry[]
  /** How many models the gateway would carry from here. */
  offerableCount: number
  detail: ProviderDetail
  /** The install and how it runs, as the agent last reported them; null for the box or without a report. */
  managed: ProviderManaged | null
  /**
   * Its agent speaks install and power, so `managed` is what it found rather
   * than fields an older agent leaves empty; null without a hello (and for the box).
   */
  speaksLifecycle: boolean | null
  /**
   * What the box asks of it (the policy): the pinned release, run or not,
   * start on its own. Null for this box's own, which has no lifecycle here.
   */
  asked: {
    pin: string | null
    wanted: PowerWanted | null
    alwaysOn: boolean | null
  } | null
  /** The newest stable release and how many it runs behind; null when there is nothing to update. */
  update: {
    latest: string | null
    behind: number
  } | null
}

export type Chain = {
  providers: {
    machines: number
    reachable: number
    offerable: number
  }
  gateway: {
    configured: boolean
    routes: number
    synced: number
    fromConfig: number
    error: string | null
  }
  consumers: {
    name: string
    kind: 'ui' | 'automation' | 'app'
    note: string
  }[]
}

export type ProvidersData = {
  machines: ProviderMachine[]
  chain: Chain
  /** The machine the picker opens on when the URL names none. */
  defaultMachine: string | null
  /**
   * The one provider whose own log this box ships, and the Loki stack label
   * it arrives under. A model server off this box has no container here to
   * select logs by: a bridge reads its WebSocket and pushes to Loki.
   */
  logs: {
    machine: string
    stack: string
  } | null
}
