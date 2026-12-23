// The picture of a service: its own mark from public/, found by the module's id.

/** The files `public/icon-*` this build carries (vite.config.ts, vitest.config.ts). */
declare const __MARKS__: readonly string[]

/** Modules whose id is not the name of what they run. */
const RUNS: Record<string, string> = {
  aoe: 'age-of-empires',
  'app-db': 'postgres',
  intercept: 'mitmproxy',
  league: 'league-of-legends',
  logging: 'loki',
  monitoring: 'grafana',
  'proton-bridge': 'proton-mail',
  calibre: 'calibre-web',
  cloudflared: 'cloudflare',
  downloads: 'qbittorrent',
  registry: 'zot',
  tv: 'jellyfin',
  'wg-easy': 'wireguard',
  whatsapp: 'matrix',
}

const FILES = new Map(
  __MARKS__.map((f) => [f.slice('icon-'.length).replace(/\.\w+$/, ''), `/${f}`]),
)

/** The mark of a module, null when it has none; `logo` is what its own page wears. */
export function markOf(module: string, logo?: string): string | null {
  const base = module.replace(/-mcp$/, '')
  return FILES.get(RUNS[base] ?? base) ?? logo ?? null
}
