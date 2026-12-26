// The computer an app runs on, as its own service tells it: read and changed
// without the box. Matches agent/app/src/machine.rs.
import type {
  Dashboard,
  LogLine,
  Look,
  RemovalChoice,
  RemovalPreview,
  SettingKey,
  Usage,
} from '../../host/controller/generated'
import type { Scheme } from '../theme'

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
  /** It is installed here, and not by the system's own configuration. */
  removable: boolean
  app: { version: string; usage: Usage; log: LogLine[] }
  prefs: { menu_bar_icon: boolean; theme: Scheme }
  /** The box that let this app in. */
  device: { host: string | null } | null
  joining:
    | null
    | { step: 'asking' }
    | { step: 'waiting'; digits: string }
    | { step: 'failed'; why: string }
  /** A home it was told a code of; null while there is none. */
  meet: MeetView | null
  boxUrl: string | null
}

/** Matches `View` in agent/src/meeting/join.rs. */
export type MeetView = {
  stage: 'looking' | 'met' | 'waiting' | 'joined' | 'ended'
  home?: { name: string; key: string; at: string }
  why?: string
}

/** The home's code, and whether it can have one now. Matches `Shown` in agent/src/meeting/mod.rs. */
export type ShownCode = {
  on: boolean
  /** To type, and to scan; `until` is Unix seconds. */
  code?: string
  link?: string
  until?: number
  why?: string
}

/** All that may be asked here: a fixed list on the other side too. */
export type Ask =
  | { do: 'set'; key: SettingKey; value: boolean }
  | { do: 'prefs'; change: Partial<ThisComputer['prefs']> }
  | { do: 'open_box'; path: string }
  | { do: 'update'; version: string }
  | { do: 'auto_update'; on: boolean }
  /** One switch of what the server may use here, by the name its service gave it. */
  | { do: 'allow'; entry: string; on: boolean }
  /** One of its apps is open to the home network, or not. */
  | { do: 'app_network'; app: string; on: boolean }
  /** One of its apps moves to its newer tested version. */
  | { do: 'app_update'; app: string }
  /** Which file a tool is on this computer; none forgets the one picked. */
  | { do: 'pick_tool'; tool: string; file?: string }
  | { do: 'open_url'; url: string }
  /** This computer keeps a home of its own from now on; its page, in the browser. */
  | { do: 'start_home' | 'open_home' }
  /** The server's page that lets this app in, in the browser, which sends its link back. */
  | { do: 'let_in'; tunnel: boolean }
  /** Whether the home its code led to is theirs. */
  | { do: 'answer'; mine: boolean }
  /** Daedalus leaves this computer. */
  | { do: 'uninstall'; choice: RemovalChoice }
  /** One of its apps leaves it; null only says what would go. */
  | { do: 'app_remove'; app: string; data: boolean | null }
  /** A zip, in base64: saved with the downloads. */
  | { do: 'save_report'; data: string }
  | {
      do:
        | 'check_updates'
        | 'restart_claude'
        | 'open_logs'
        | 'open_claude_log'
        | 'show_status'
        | 'open_login_items'
        | 'tunnel'
        | 'log_out'
        | 'forget_device'
        | 'cancel_join'
        | 'finish_join'
        | 'end_meet'
        | 'quit'
    }

export type Computer = {
  /** The log lines after the ones already held. */
  read(after: { service: number; own: number }): Promise<ThisComputer>
  /** Its logs and its state, for a report. */
  report(): Promise<{ name: string; text: string }[]>
  /** What it has set up, ours or not; not a part of a report. */
  inventory(): Promise<Look>
  /** Words to show, if any. Rejects with why not. */
  ask(what: Ask): Promise<string | null>
  /** The home's code, for another computer or a phone; without `show`, only whether there can be one. */
  code(show: boolean): Promise<ShownCode>
  /** What removing Daedalus here would do; nothing is done. */
  removal(): Promise<RemovalPreview>
  /** The one text the box gives, to let this app or this computer in. */
  join(text: string, tunnel: boolean): Promise<string | null>
}
