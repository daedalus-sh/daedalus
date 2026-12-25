import type { Stream } from './log-source'

// What people use, one by one: each has its own page at /services/<id>. A module can hold several (the
// `tv` module runs Jellyfin and Radarr), and a page the modules bring can too (`option` picks one).
// A page of the Apps place that is not here gets a service of its own from its tab, so nothing the
// server runs is without a page (lib/places.ts `servicesOf`).

export type Service = {
  id: string
  name: string
  /** What it is, in a few words. */
  line: string
  /** The page that draws its content, `<category>/<tab>`, and which service of it. */
  page: string
  option?: string
  /** The module that is switched on and off. */
  module: string
  /** Its containers, where the module holds other services' too. */
  runs?: readonly string[]
  /** Its own address in the module, where the module has several. */
  web?: string
  /** Where its lines are, for what is not a container. */
  logs?: Stream
  words?: string
  /** Its picture, where its page brings one. */
  logo?: string
}

/** A service a module brings itself, in its page folder's `service.ts`: the shell names none of these. */
export type ModuleService = Service & {
  /** The entry of the Apps menu it stands under (lib/places.ts). */
  place: string
  /** Its picture, `public/icon-<mark>.svg`. */
  mark: string
}

export const MODULE_SERVICES: readonly ModuleService[] = Object.values(
  import.meta.glob<ModuleService>('../module-pages/*/service.ts', {
    eager: true,
    import: 'default',
  }),
)

const s = (
  id: string,
  name: string,
  line: string,
  page: string,
  module = id,
  rest: Partial<Service> = {},
): Service => ({ id, name, line, page, module, ...rest })

export const SERVICES: readonly Service[] = [
  s('jellyfin', 'Jellyfin', 'Films and shows', 'media/jellyfin', 'tv', {
    runs: ['jellyfin'],
    words: 'tv movies series watch streaming',
  }),
  s('calibre', 'Calibre-Web', 'Your books', 'media/calibre', 'calibre-web', {
    words: 'ebooks library kindle',
  }),
  s('ryot', 'Ryot', 'What you watched and read', 'media/ryot', 'ryot', { words: 'log history' }),
  s('seerr', 'Seerr', 'Ask for a film or a show', 'media/wanted', 'seerr', {
    option: 'seerr',
    words: 'requests',
  }),
  s('sonarr', 'Sonarr', 'Finds shows', 'media/wanted', 'tv', {
    option: 'sonarr',
    runs: ['sonarr'],
    words: 'series episodes wanted',
  }),
  s('radarr', 'Radarr', 'Finds films', 'media/wanted', 'tv', {
    option: 'radarr',
    runs: ['radarr'],
    words: 'movies wanted',
  }),
  s('bazarr', 'Bazarr', 'Finds subtitles', 'media/wanted', 'tv', {
    option: 'bazarr',
    runs: ['bazarr', 'subgen'],
    words: 'subtitles whisper',
  }),
  s('recyclarr', 'Recyclarr', 'Keeps the quality rules', 'media/wanted', 'recyclarr', {
    option: 'recyclarr',
  }),
  s('prowlarr', 'Prowlarr', 'Searches for films and shows', 'media/indexer', 'tv', {
    runs: ['prowlarr'],
    words: 'indexers flaresolverr torrents search',
  }),
  s('qbittorrent', 'qBittorrent', 'Downloads from torrents', 'media/downloaders', 'tv', {
    option: 'qbt',
    runs: ['qbittorrent'],
  }),
  s('nzbget', 'NZBGet', 'Downloads from Usenet', 'media/downloaders', 'tv', {
    option: 'nzb',
    runs: ['nzbget'],
  }),
  s('metube', 'MeTube', 'Saves videos from the web', 'media/downloaders', 'metube', {
    option: 'metube',
    words: 'youtube',
  }),
  s('shelfmark', 'Shelfmark', 'Finds books', 'media/downloaders', 'shelfmark', {
    option: 'shelfmark',
    words: 'ebooks',
  }),
  s('cleanuparr', 'Cleanuparr', 'Removes stuck downloads', 'media/cleanup', 'cleanuparr', {
    option: 'cleanuparr',
  }),
  s('janitorr', 'Janitorr', 'Clears out what nobody watched', 'media/cleanup', 'janitorr', {
    option: 'janitorr',
    words: 'delete space',
  }),
  s('immich', 'Immich', 'Your photos and videos', 'home/photos', 'immich', {
    words: 'pictures camera',
  }),
  s('nextcloud', 'Nextcloud', 'Files and documents', 'home/files', 'nextcloud', { words: 'sync' }),
  s('stirling-pdf', 'Stirling PDF', 'Works on PDF files', 'home/tools', 'stirling-pdf'),
  s(
    'home-assistant',
    'Home Assistant',
    'Lights and phones and computers at home',
    'home/house',
    undefined,
    {
      words: 'smart automation',
    },
  ),
  s('open-webui', 'Open WebUI', 'Chat with any model', 'ai/consumers', 'open-webui', {
    option: 'open-webui',
    words: 'chat gpt',
  }),
  s('n8n', 'n8n', 'Automations', 'ai/consumers', 'n8n', { option: 'n8n', words: 'workflows' }),
  s('hermes-agent', 'Hermes Agent', 'An assistant you write to', 'ai/hermes-agent'),
  s('claude', 'Claude', 'Claude Code on the home computer', 'system/claude', 'claude', {
    logs: { unit: 'daedalus-claude-rc.service' },
    words: 'code sessions remote control',
  }),
  s('t3code', 'T3 Code', 'Coding agents in the browser', 'system/t3code'),
  s('getbased', 'getbased', 'Your blood tests', 'health/record', 'getbased', { words: 'labs' }),
  s('grocy', 'Grocy', 'Food at home and shopping', 'health/pantry', 'grocy', { words: 'pantry' }),
  s('minecraft', 'Minecraft', 'Your Paper server', 'gaming/minecraft'),
  s('factorio', 'Factorio', 'Your factory server', 'gaming/factorio'),
  s(
    'proton-mail',
    'Proton Mail',
    'Your mail, for Claude',
    'communications/proton',
    'proton-bridge',
    {
      words: 'email bridge inbox',
    },
  ),
  s(
    'whatsapp',
    'WhatsApp and LinkedIn',
    'Your chats, for Claude',
    'communications/matrix',
    'matrix',
    {
      words: 'matrix synapse bridge messages',
    },
  ),
  ...MODULE_SERVICES,
]

export const serviceKey = (id: string) => `service:${id}`
