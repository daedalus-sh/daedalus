import type { NavigateOptions } from '@tanstack/react-router'
import {
  Activity,
  AppWindow,
  ArrowDownToLine,
  Clapperboard,
  CodeXml,
  Contrast,
  Dumbbell,
  Folder,
  Gamepad2,
  Hammer,
  HardDrive,
  History,
  House,
  Inbox,
  Layers,
  LayoutGrid,
  type LucideIcon,
  MessagesSquare,
  MonitorSmartphone,
  Network,
  PanelTop,
  Plug,
  Plus,
  Route,
  ScrollText,
  Server,
  Settings,
  Settings2,
  SlidersHorizontal,
  Sofa,
  Sparkles,
  TriangleAlert,
  UserRound,
  Users,
  Wrench,
} from 'lucide-react'
import { homeComputer } from './home-computer'
import { type ModuleManifest, nixModulesOf } from './modules/manifest'
import { MODULE_SERVICES, SERVICES, type Service, serviceKey } from './services'
import type { SettingsTab } from './settings-tabs'

// The one map of the interface: three places, the items inside each, and which pages an item holds.
// The bar, the tab row, a page's title, the phone and Search all read it.
//
// A page has a key: `<category>/<tab>` for one the modules bring, `settings:<tab>` and `apps:<tab>`
// for the tabs of those two, a path for the rest. A page the map does not name goes to its category's
// item (`REST`), so nothing the home runs is ever without a place.

export type PlaceId = 'home' | 'apps' | 'computers' | 'here' | 'settings'

export type Item = {
  id: string
  label: string
  icon: LucideIcon
  /** Its pages in the order of its tab row. */
  pages: readonly string[]
  /** What a person may call it in Search. */
  words: string
}

export type Place = { id: PlaceId; label: string; icon: LucideIcon; items: readonly Item[] }

export type Page = {
  key: string
  label: string
  to: NavigateOptions
  words: string
  /** The modules it is about: what its settings button opens. */
  fronts: readonly string[]
  /** The page of a module its content comes from, when that is not its key. */
  tab?: string
  /** Its subject is switched off here. */
  off?: boolean
}

/** The pages the modules bring to an entry of the menu. */
const pagesUnder = (place: string) =>
  MODULE_SERVICES.filter((s) => s.place === place).map((s) => s.page)

const wordsOf = (page: string) =>
  MODULE_SERVICES.filter((s) => s.page === page).flatMap((s) => [s.name, s.words ?? ''])

const item = (
  id: string,
  label: string,
  icon: LucideIcon,
  words: string,
  pages: readonly string[],
): Item => ({ id, label, icon, words, pages })

export const PLACES: readonly Place[] = [
  {
    id: 'home',
    label: 'Home',
    icon: House,
    items: [
      item('home', 'Home', House, 'start', ['/']),
      item('problems', 'Problems', TriangleAlert, 'wrong broken down failed fault', ['/problems']),
      item('waiting', 'Waiting for you', Inbox, 'to do pending', ['/waiting']),
      item('lately', 'Lately', History, 'activity', ['/lately']),
    ],
  },
  {
    id: 'apps',
    label: 'Apps',
    icon: LayoutGrid,
    items: [
      item('all', 'All apps', LayoutGrid, 'services list', ['apps:apps']),
      item('yours', 'Your apps', AppWindow, 'own built sites', ['apps:yours']),
      item('media', 'Media', Clapperboard, 'films series books music', [
        'apps:media',
        'media/jellyfin',
        'media/calibre',
        'media/ryot',
        'media/wanted',
        'media/indexer',
        'media/downloaders',
        'media/cleanup',
      ]),
      item('household', 'Household', Sofa, 'house family', [
        'apps:household',
        'home/photos',
        'home/files',
        'home/finance',
        'home/tools',
        'home/house',
      ]),
      item('ai', 'AI', Sparkles, 'assistant chat', [
        'apps:ai',
        'ai/hermes-agent',
        'system/claude',
        'system/t3code',
      ]),
      item('health', 'Food and fitness', Dumbbell, 'health food training', [
        'apps:health',
        'health/record',
        'health/pantry',
        'health/training',
        'health/nutrition',
      ]),
      item('games', 'Games', Gamepad2, 'gaming play servers', [
        'apps:games',
        'gaming/minecraft',
        'gaming/factorio',
        ...pagesUnder('games'),
      ]),
      item('messages', 'Messages', MessagesSquare, 'communications chat mail', [
        'apps:messages',
        'communications/proton',
        'communications/matrix',
      ]),
      item('add', 'Add apps', Plus, 'catalog install remove package connector', ['/catalog']),
    ],
  },
  {
    id: 'computers',
    label: 'Computers',
    icon: MonitorSmartphone,
    items: [
      item('all', 'All computers', MonitorSmartphone, 'devices phones machines', ['/computers']),
      item('roles', 'What each does', Route, 'models runners', ['/computers/roles']),
      item('tools', 'Tools', Wrench, 'programs versions claude codex t3', ['/computers/tools']),
      item('models', 'Models', Sparkles, 'ai lemonade', [
        'ai/providers',
        'ai/gateway',
        'ai/consumers',
      ]),
      item('manage', 'Add and manage', Settings2, 'approve pair remove', ['/computers/manage']),
    ],
  },
]

/**
 * The computer that keeps the home: a thing in Computers, called by its own name, with what it does
 * for every other as its pages.
 */
export const HERE: Place = {
  id: 'here',
  get label() {
    return homeComputer()
  },
  icon: Server,
  items: [
    item('overview', 'Overview', PanelTop, 'server host uptime load', ['/computers/home']),
    item('health', 'Health', Activity, 'monitoring checks', [
      '/computers/home/health',
      '/computers/home/history',
      'monitoring/probes',
      'monitoring/alerts',
      'communications/relay',
      'monitoring/metrics',
    ]),
    item('updates', 'Updates', ArrowDownToLine, 'versions upgrade', [
      'system/updates',
      '/computers/home/versions',
      '/computers/home/updated',
    ]),
    item('logs', 'Logs', ScrollText, 'lines errors loki', ['/logs', 'monitoring/logs']),
    item('network', 'Network', Network, 'internet connection', [
      'network/general',
      'network/wireguard',
      'network/outbound',
      'network/proxy',
      'network/dns',
      'network/dhcp',
      'settings:network',
      'network/intercept',
      'network/speed',
      'network/meeting',
    ]),
    item('storage', 'Storage', HardDrive, 'space data', [
      'system/pools',
      'system/disks',
      'system/backups',
      'database/postgres',
      'database/garage',
    ]),
    item('builds', 'Builds', Hammer, 'deploy ci', [
      '/computers/home/builds',
      'actions/runs',
      'actions/workflows',
      'actions/minutes',
      'actions/runners',
      '/computers/home/images',
      '/computers/home/packages',
      'system/shotter',
    ]),
    item('system', 'System', Layers, 'machine', [
      '/computers/home/running',
      '/computers/home/setup',
      'monitoring/jobs',
      'system/host',
      'system/memory',
      'system/build',
      'system/board',
      '/computers/home/nixos',
      'settings:infrastructure',
    ]),
  ],
}

/** Reached from the person at the foot of the bar, not one of the three. */
export const SETTINGS: Place = {
  id: 'settings',
  label: 'Settings',
  icon: Settings,
  items: [
    item('general', 'General', SlidersHorizontal, 'identity', ['settings:general']),
    item('you', 'You', UserRound, 'profile account', ['/profile']),
    item('people', 'People', Users, 'accounts', ['settings:people', 'home/signin']),
    item('accounts', 'Accounts', Plug, 'integrations', ['settings:accounts']),
    item('appearance', 'Appearance', Contrast, 'theme', ['settings:appearance']),
    item('repository', 'Site files', Folder, 'config', ['settings:repository']),
    item('developer', 'Developer', CodeXml, 'advanced', ['settings:developer']),
  ],
}

const ALL: readonly Place[] = [...PLACES, HERE, SETTINGS]

/** Where a page the map does not name goes: its category's item. */
const REST: Record<string, readonly [PlaceId, string]> = {
  apps: ['apps', 'all'],
  settings: ['settings', 'general'],
  media: ['apps', 'media'],
  home: ['apps', 'household'],
  ai: ['apps', 'ai'],
  health: ['apps', 'health'],
  gaming: ['apps', 'games'],
  communications: ['apps', 'messages'],
  computers: ['here', 'overview'],
  network: ['here', 'network'],
  database: ['here', 'storage'],
  actions: ['here', 'builds'],
  monitoring: ['here', 'health'],
  system: ['here', 'system'],
}

/** Pages with an address of their own. */
const FIXED: Record<
  string,
  { label: string; to: NavigateOptions; words?: string; fronts?: readonly string[] }
> = {
  '/': { label: 'Home', to: { to: '/' } },
  '/problems': { label: 'Problems', to: { to: '/problems' }, words: 'health error muted' },
  '/waiting': {
    label: 'Waiting for you',
    to: { to: '/waiting' },
    words: 'ends expire expiry renew domain certificate key approve restart setup',
  },
  '/lately': {
    label: 'Lately',
    to: { to: '/lately' },
    words: 'happened history changes updated deployed news',
  },
  '/computers': { label: 'All computers', to: { to: '/computers' } },
  '/computers/roles': {
    label: 'What each does',
    to: { to: '/computers/roles' },
    words: 'alias placement lemonade santree claude games switches',
  },
  '/computers/tools': {
    label: 'Tools',
    to: { to: '/computers/tools' },
    words: 'claude code codex t3 homebrew npm version update install command line',
  },
  '/computers/manage': {
    label: 'Add and manage',
    to: { to: '/computers/manage' },
    words: 'join approve pair phone iphone computer install key revoke',
  },
  '/catalog': { label: 'Add apps', to: { to: '/catalog' } },
  '/computers/home': {
    label: 'Overview',
    to: { to: '/computers/home' },
    words: 'verdict heat temperature processor space reboot',
  },
  '/computers/home/health': {
    label: 'Now',
    to: { to: '/computers/home/$page', params: { page: 'health' } },
    words: 'heat processor memory network vitals verdict',
  },
  '/computers/home/history': {
    label: 'History',
    to: { to: '/computers/home/$page', params: { page: 'history' } },
    words: '30 days broke uptime went wrong',
  },
  '/computers/home/versions': {
    label: 'All',
    to: { to: '/computers/home/$page', params: { page: 'versions' } },
    words: 'every version changelog release notes',
  },
  '/computers/home/updated': {
    label: 'History',
    to: { to: '/computers/home/$page', params: { page: 'updated' } },
    words: 'updated rolled back past',
  },
  '/computers/home/running': {
    label: 'Everything that runs',
    to: { to: '/computers/home/$page', params: { page: 'running' } },
    words: 'containers services units helpers timers',
  },
  '/computers/home/setup': {
    label: 'Setup',
    to: { to: '/computers/home/$page', params: { page: 'setup' } },
    words: 'open ports firewall dns ssh sharing samba nfs starts by itself',
  },
  '/computers/home/nixos': {
    label: 'NixOS',
    to: { to: '/computers/home/$page', params: { page: 'nixos' } },
    words: 'generations go back restart operating system',
  },
  '/computers/home/builds': {
    label: 'Builds',
    to: { to: '/computers/home/$page', params: { page: 'builds' } },
    words: 'builder railpack buildkit queue image',
  },
  '/computers/home/images': {
    label: 'Images',
    to: { to: '/computers/home/$page', params: { page: 'images' } },
    words: 'container registry docker zot',
    fronts: ['registry'],
  },
  '/computers/home/packages': {
    label: 'Packages',
    to: { to: '/computers/home/$page', params: { page: 'packages' } },
    words: 'npm registry verdaccio',
    fronts: ['verdaccio'],
  },
  '/logs': {
    label: 'Every log',
    to: { to: '/logs' },
    words: 'search containers services units streams',
  },
  '/profile': { label: 'You', to: { to: '/profile' }, words: 'passkeys picture name email me' },
}
const APPS_PAGES: Record<string, readonly [label: string, words: string]> = {
  apps: ['All apps', 'list'],
  yours: ['Your apps', 'websites pages vercel'],
  media: ['Media', ''],
  household: ['Household', ''],
  ai: ['AI', ''],
  health: ['Food and fitness', ''],
  games: ['Games', ''],
  messages: ['Messages', ''],
}
const SETTINGS_PAGES: Record<SettingsTab, readonly [label: string, words: string]> = {
  general: ['General', 'hostname domain timezone name language mail'],
  people: ['People', 'owner member guest invite password role'],
  network: ['Addresses', 'lan ip gateway inbound outbound settings hostname'],
  repository: ['Site files', 'git repository site.json commit'],
  infrastructure: ['Who does what', 'roles modules switch enable stacks exporters'],
  accounts: ['Accounts', 'cloudflare github vercel token mail relay credentials'],
  appearance: ['Appearance', 'dark light preset colour color'],
  developer: ['Developer', 'engine override mcp tokens'],
}

/** The names of pages whose module calls them something else. */
/** Module pages that another page stands in for. */
const DRAWN_ELSEWHERE = new Set(['system/zot', 'system/verdaccio'])

const LABELS: Record<string, string> = {
  'home/signin': 'Signing in',
  'system/shotter': 'Browser runs',
  'network/general': 'Overview',
  'network/proxy': 'Traffic',
  'network/dns': 'Names',
  'network/dhcp': 'At home',
  'network/intercept': 'Inspect',
  'network/speed': 'Speed',
  'network/meeting': 'Meeting point',
  'monitoring/logs': 'Log store',
  'communications/relay': 'Mail',
  'monitoring/probes': 'Is it up',
  'system/host': 'Performance',
  'system/updates': 'Ready',
  'system/build': 'Hardware',
  'actions/runs': 'GitHub runs',
}

/** Everyday words, and what else is on the page. */
const WORDS: Record<string, string> = {
  'media/jellyfin': 'tv films movies series watch streaming',
  'media/calibre': 'books ebooks library kindle',
  'media/ryot': 'watched read log history',
  'media/wanted': 'radarr sonarr bazarr seerr recyclarr movies requests subtitles',
  'media/indexer': 'prowlarr flaresolverr torrents search',
  'media/downloaders': 'qbittorrent nzbget metube shelfmark torrent usenet downloads youtube',
  'media/cleanup': 'cleanuparr janitorr delete space',
  'home/photos': 'immich pictures camera',
  'home/files': 'documents sync',
  'home/finance': 'money investments',
  'home/tools': 'stirling pdf',
  'home/house': 'home assistant lights',
  'home/signin': 'pocket id passkeys login users groups',
  'ai/consumers': 'open webui chat n8n',
  'ai/providers': 'lemonade models gpu',
  'ai/gateway': 'litellm requests tokens keys mcp tools',
  'system/claude': 'claude code sessions remote control',
  'system/t3code': 't3 code agents',
  'health/record': 'getbased blood labs',
  'health/pantry': 'grocy food stock shopping',
  'health/training': 'hevy gym workouts',
  'health/nutrition': 'yazio calories meals',
  'communications/proton': 'email mail proton bridge inbox',
  'communications/matrix': 'whatsapp linkedin synapse chats',
  'communications/relay': 'email smtp sending mail',
  'system/host': 'cpu temperature fans graphics power reboot',
  'system/memory': 'ram swap',
  'system/build': 'parts processor case cooler',
  'system/board': 'motherboard bios firmware',
  'system/pools': 'zfs space snapshots',
  'system/disks': 'drives smart ssd hdd',
  'system/backups': 'syncoid copies restore',
  'system/shotter': 'browser runs screenshots chromium',
  'system/updates': 'images containers changelog nixos engine release notes',
  'monitoring/alerts': 'grafana mail warnings problems',
  'monitoring/probes': 'gatus up down status checks',
  'monitoring/metrics': 'prometheus exporters figures',
  'monitoring/logs': 'loki alloy errors',
  'monitoring/jobs': 'healthchecks timers cron schedule',
  'network/general': 'internet uplink ddns public address',
  'network/wireguard': 'vpn wireguard cloudflare tunnel coming in',
  'network/outbound': 'gluetun vpn exits going out proton',
  'network/proxy': 'traefik web door certificates routes https',
  'network/dns': 'pihole names blocking ads',
  'network/dhcp': 'leases phones and computers at home reservations ip',
  'network/intercept': 'mitmproxy inspector traffic',
  'network/speed': 'myspeed line speedtest bandwidth',
  'network/meeting': 'join code relay iroh computers find each other',
  'database/postgres': 'sql database pg',
  'database/garage': 's3 files buckets object store',
  'actions/runs': 'github actions ci checks',
  'actions/runners': 'github macs',
}

const HOLDER = new Map<string, readonly [Place, Item]>()
for (const place of ALL)
  for (const it of place.items) for (const p of it.pages) HOLDER.set(p, [place, it])

/** The place and the item a page belongs to. */
export function placeOf(key: string): readonly [Place, Item] {
  if (key.startsWith('service:')) {
    const [place, it] = placeOf(tabOfService(key.slice('service:'.length)))
    if (place.id === 'apps') return [place, it]
    // One whose content comes from a page of Models: Open WebUI, from who uses the models.
    const apps = ALL.find((p) => p.id === 'apps') as Place
    return [apps, apps.items.find((i) => i.id === 'ai') as Item]
  }
  const held = HOLDER.get(key)
  if (held !== undefined) return held
  const [placeId, itemId] = REST[key.split(/[/:]/).find((x) => x !== '') ?? ''] ?? [
    'apps',
    'household',
  ]
  const place = ALL.find((p) => p.id === placeId) as Place
  return [place, place.items.find((i) => i.id === itemId) as Item]
}

/** What a page only some homes have is, under its name. */
const LINES: Record<string, string> = {
  'home/finance': 'What you own and spend',
  'health/training': 'Your workouts',
  'health/nutrition': 'What you ate',
}

/** Services of pages no one planned for, by id: `servicesOf` fills it. */
const BROUGHT = new Map<string, Service>()

const tabOfService = (id: string): string =>
  (SERVICES.find((s) => s.id === id) ?? BROUGHT.get(id))?.page ?? id

/** The services of this home, each with whether it is switched off, in the order of the table. */
export function servicesOf(modules: readonly ModuleManifest[]): (Service & { off: boolean })[] {
  const out = modules.flatMap((m) =>
    m.tabs.flatMap((t) => {
      const page = `${m.id}/${t.id}`
      const known = SERVICES.filter((s) => s.page === page)
      if (known.length > 0) return known.map((s) => ({ ...s, off: t.off === true }))
      if (placeOf(page)[0].id !== 'apps') return []
      const fronts = nixModulesOf(t)
      const id = SERVICES.some((s) => s.id === t.id) ? `${m.id}-${t.id}` : t.id
      const made: Service = {
        id,
        name: t.label,
        line: LINES[page] ?? '',
        page,
        module: fronts[0] ?? t.id,
        ...(t.logo === undefined ? {} : { logo: `/${t.logo.replace(/^\//, '')}` }),
      }
      BROUGHT.set(id, made)
      return [{ ...made, off: t.off === true }]
    }),
  )
  const at = (s: Service) => {
    const i = SERVICES.findIndex((x) => x.id === s.id)
    return i === -1 ? SERVICES.length : i
  }
  return out.sort((a, b) => at(a) - at(b))
}

/** Every page this home has, in no order. */
export function allPages(modules: readonly ModuleManifest[]): Page[] {
  const tabs = (
    of: 'apps' | 'settings',
    all: Record<string, readonly [label: string, words: string]>,
  ): Page[] =>
    Object.entries(all).map(([tab, [label, words]]) => ({
      key: `${of}:${tab}`,
      label,
      to: { to: `/${of}`, search: { tab } } as NavigateOptions,
      words,
      fronts: [],
    }))
  return [
    ...Object.entries(FIXED).map(([key, p]) => ({ key, words: '', fronts: [], ...p })),
    ...tabs('apps', APPS_PAGES),
    ...tabs('settings', SETTINGS_PAGES),
    ...servicesOf(modules).map(
      (s): Page => ({
        key: serviceKey(s.id),
        label: s.name,
        to: { to: '/services/$id', params: { id: s.id } },
        words: [s.line, s.words, s.module, s.page].join(' '),
        fronts: [s.module],
        tab: s.page,
        ...(s.off ? { off: true } : {}),
      }),
    ),
    ...modules.flatMap((m) =>
      m.tabs.flatMap((t): Page[] => {
        const key = `${m.id}/${t.id}`
        // Its services are its pages, and some pages are drawn elsewhere.
        if (placeOf(key)[0].id === 'apps' || DRAWN_ELSEWHERE.has(key)) return []
        return [
          {
            key,
            label: LABELS[key] ?? t.label,
            to: { to: '/c/$category', params: { category: m.id }, search: { tab: t.id } },
            words: [WORDS[key], ...wordsOf(key), t.label, t.id, m.label, ...nixModulesOf(t)].join(
              ' ',
            ),
            fronts: nixModulesOf(t),
            ...(t.off === true ? { off: true } : {}),
          },
        ]
      }),
    ),
  ]
}

/** An item's pages here, in its order; the ones the map does not name come last. */
export function pagesOf(it: Item, modules: readonly ModuleManifest[]): Page[] {
  const at = (p: Page) => {
    const i = it.pages.indexOf(p.tab ?? p.key)
    return i === -1 ? it.pages.length : i
  }
  return allPages(modules)
    .filter((p) => placeOf(p.key)[1] === it)
    .sort((a, b) => at(a) - at(b))
}

/** A place's items here, each with its pages; one with none is not offered. */
export function itemsOf(
  place: Place,
  modules: readonly ModuleManifest[],
): { item: Item; pages: Page[] }[] {
  return place.items
    .map((it) => ({ item: it, pages: pagesOf(it, modules) }))
    .filter((x) => x.pages.length > 0)
}
