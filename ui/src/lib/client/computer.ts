// The computer an app runs on, as its own service tells it: read and changed
// without the box. Matches agent/app/src/machine.rs.
import type {
  ProviderReport,
  SettingKey,
  StatusDocument,
  Telemetry,
  TelemetryLevel,
} from '../../host/controller/generated'
import type { Scheme } from '../theme'

/** One process (agent/src/core/usage.rs). */
export type Usage = {
  pid: number
  cpu_secs: number
  memory_bytes: number | null
  threads: number | null
}

/** agent/src/core/logring.rs */
export type LogLine = { seq: number; at: string; level: string; text: string }

type Count = { lines: number; bytes: number; last_at: string | null }
/** agent/src/core/shared/traffic.rs */
export type Traffic = {
  sent: Count
  received: Count
  connections: number
  kinds: (Count & { kind: string; dir: 'out' | 'in' })[]
  history: { start: number; sent: number; received: number; games: number }[]
  bucket_secs: number
}

/** agent/src/node/playing.rs */
export type Playing = {
  /** The integration's name. */
  name: string
  running: boolean
  phase: string | null
  detail: string | null
  since: string | null
  error: string | null
}

export type Dashboard = {
  status: StatusDocument
  telemetry: Telemetry | null
  telemetry_level: TelemetryLevel
  traffic: Traffic | null
  /** By the integration's id. */
  games: Record<string, Playing>
  providers: ProviderReport | null
  service: Usage
  log: LogLine[]
  log_level: string
}

export type ThisComputer = {
  platform: 'windows' | 'macos' | 'linux'
  /** Why the service did not answer; its `dashboard` is null then. */
  error: string | null
  /** The service is switched off in the system's own settings. */
  switchedOff: boolean
  dashboard: Dashboard | null
  mayChange: boolean
  /** This computer is the box. */
  controller: boolean
  app: { version: string; usage: Usage; log: LogLine[] }
  prefs: { menu_bar_icon: boolean; theme: Scheme }
  /** The box that let this app in. */
  device: { host: string | null } | null
  joining:
    | null
    | { step: 'asking' }
    | { step: 'waiting'; digits: string }
    | { step: 'failed'; why: string }
  boxUrl: string | null
}

/** All that may be asked here: a fixed list on the other side too. */
export type Ask =
  | { do: 'set'; key: SettingKey; value: boolean }
  | { do: 'prefs'; change: Partial<ThisComputer['prefs']> }
  | { do: 'open_box'; path: string }
  | { do: 'update'; version: string }
  | { do: 'auto_update'; on: boolean }
  | { do: 'open_url'; url: string }
  | {
      do:
        | 'check_updates'
        | 'update_claude'
        | 'restart_claude'
        | 'open_logs'
        | 'open_claude_log'
        | 'show_status'
        | 'open_machine'
        | 'open_login_items'
        | 'tunnel'
        | 'log_out'
        | 'uninstall'
        | 'forget_device'
        | 'cancel_join'
        | 'quit'
    }

export type Computer = {
  /** The log lines after the ones already held. */
  read(after: { service: number; own: number }): Promise<ThisComputer>
  /** Words to show, if any. Rejects with why not. */
  ask(what: Ask): Promise<string | null>
  /** The one text the box gives, to let this app or this computer in. */
  join(text: string, tunnel: boolean): Promise<string | null>
}
