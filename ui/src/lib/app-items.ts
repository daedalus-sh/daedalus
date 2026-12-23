import {
  Braces,
  Clock,
  Database,
  Globe,
  History,
  KeyRound,
  type LucideIcon,
  PanelTop,
  ScrollText,
  Shield,
  SlidersHorizontal,
} from 'lucide-react'

/** What is inside one of our apps, in the bar's order. The ids are its page's `?tab=`. */
export const APP_ITEMS = [
  { id: 'overview', label: 'Overview', icon: PanelTop, words: '' },
  { id: 'deployments', label: 'What changed', icon: History, words: 'deployments builds versions' },
  { id: 'logs', label: 'Logs', icon: ScrollText, words: 'errors lines' },
  { id: 'access', label: 'Visitors', icon: Globe, words: 'access traffic requests countries' },
  { id: 'database', label: 'Database', icon: Database, words: 'postgres data' },
  { id: 'vpn', label: 'VPN', icon: Shield, words: 'egress gluetun tunnel' },
  { id: 'tasks', label: 'Tasks', icon: Clock, words: 'schedule cron jobs' },
  { id: 'variables', label: 'Variables', icon: Braces, words: 'environment env' },
  { id: 'secrets', label: 'Secrets', icon: KeyRound, words: 'environment env keys' },
  { id: 'settings', label: 'Settings', icon: SlidersHorizontal, words: 'exposure hostname remove' },
] as const satisfies readonly { id: string; label: string; icon: LucideIcon; words: string }[]

export type AppTab = (typeof APP_ITEMS)[number]['id']

export const isAppTab = (v: unknown): v is AppTab => APP_ITEMS.some((t) => t.id === v)

/** The items an app has. Database and VPN are facts about it; Tasks is where the first one is added. */
export const appItems = (app: { postgres: boolean; vpn: boolean }) =>
  APP_ITEMS.filter((t) => (t.id !== 'database' || app.postgres) && (t.id !== 'vpn' || app.vpn))
