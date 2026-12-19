// Which service each pinned image belongs to — the unit System › Updates
// groups by.
//
// The unit is what gets UPDATED TOGETHER. Immich's server, machine learning,
// postgres and redis are one release; the *arrs, Jellyfin and the tools that
// configure and clean up after them are one sitting, because a Sonarr major
// is also a Recyclarr and a Cleanuparr question. The nix side already names
// most of those sets: `fleet.logStacks` (exported as `/export/switches.json`'s
// `stacks`) maps every multi-container stack to its members, and a container
// missing from it is its own one-member stack. So the grouping is read first —
// a new stack groups itself — and corrected where a set spans stacks:
//
//   - FOLD names a stack that rides another: the *arr helpers into the TV
//     stack. A module may name it itself instead (its manifest's
//     `updates.with`: an MCP sidecar or a vector store into the service it
//     serves), and its group is then titled and drawn by its own `name` and
//     `icon` (`/export/updates.json`'s `groups`) where the tables below are
//     silent.
//   - a pin that is not a container (fleet.manualPins: a local build's base, a
//     build tool) belongs to the service it builds, found through the
//     containers it names; the engine's own pins name the control plane.
//
// Client-safe: pure, so the page can filter and re-sort without a round trip.

/** A stack (or lone container) whose updates are decided with another group's. */
const FOLD: Record<string, string> = {
  // The *arr ecosystem: each of these is configured against, or acts on,
  // the TV stack's Sonarr/Radarr/qBittorrent, and moves when they do.
  seerr: 'tv',
  recyclarr: 'tv',
  cleanuparr: 'tv',
  janitorr: 'tv',
  // Sidecars of one service.
  // The control plane's own container is the engine.
  'app-daedalus': 'daedalus',
}

/** How a group is titled when its id is not how people say it. */
const LABELS: Record<string, string> = {
  avahi: 'Avahi',
  tv: 'TV & *arrs',
  'app-db': 'Postgres',
  'calibre-web': 'Calibre-Web',
  daedalus: 'Daedalus',
  'daedalus-enrollment': 'Enrollment helpers',
  garage: 'Garage',
  downloads: 'VPN & downloads',
  getbased: 'getbased',
  'hermes-agent': 'Hermes Agent',
  'home-assistant': 'Home Assistant',
  intercept: 'Intercept proxy',
  'intel-gpu-exporter': 'Intel GPU exporter',
  litellm: 'LiteLLM',
  logging: 'Logging',
  metube: 'MeTube',
  myspeed: 'MySpeed',
  nzbget: 'NZBGet',
  'open-webui': 'Open WebUI',
  'pocket-id': 'Pocket ID',
  'proton-bridge': 'Proton Mail Bridge',
  qbittorrent: 'qBittorrent',
  registry: 'Registry',
  searxng: 'SearXNG',
  'stirling-pdf': 'Stirling-PDF',
  t3code: 'T3 Code',
  'wg-easy': 'WireGuard',
}

/**
 * The icon files under app/public, by name. A list rather than a probe: the
 * page is server-rendered, and an <img> that 404s would flash a broken glyph
 * before anything could swap in the monogram. service-groups.test.ts checks
 * every entry is a file that exists.
 */
export const ICON_FILES: Record<string, string> = {
  avahi: '/icon-avahi.svg',
  bazarr: '/icon-bazarr.svg',
  'calibre-web': '/icon-calibre-web.svg',
  cleanuparr: '/icon-cleanuparr.png',
  cloudflare: '/icon-cloudflare.svg',
  daedalus: '/icon.svg',
  'daedalus-enrollment': '/icon.svg',
  factorio: '/icon-factorio.png',
  garage: '/icon-garage.svg',
  gatus: '/icon-gatus.svg',
  getbased: '/icon-getbased.svg',
  gluetun: '/icon-gluetun.svg',
  gmail: '/icon-gmail.svg',
  grafana: '/icon-grafana.svg',
  grocy: '/icon-grocy.svg',
  healthchecks: '/icon-healthchecks.svg',
  'hermes-agent': '/icon-hermes-agent.png',
  hevy: '/icon-hevy.png',
  'home-assistant': '/icon-home-assistant.png',
  immich: '/icon-immich.svg',
  janitorr: '/icon-janitorr.png',
  jellyfin: '/icon-jellyfin.svg',
  lemonade: '/icon-lemonade.png',
  litellm: '/icon-litellm.png',
  loki: '/icon-loki.svg',
  metube: '/icon-metube.svg',
  minecraft: '/icon-minecraft.svg',
  mitmproxy: '/icon-mitmproxy.png',
  n8n: '/icon-n8n.png',
  nextcloud: '/icon-nextcloud.svg',
  nzbget: '/icon-nzbget.svg',
  'open-webui': '/icon-open-webui.svg',
  pihole: '/icon-pihole.svg',
  'pocket-id': '/icon-pocket-id.svg',
  postgres: '/icon-postgres.svg',
  prometheus: '/icon-prometheus.svg',
  'proton-mail': '/icon-proton-mail.svg',
  prowlarr: '/icon-prowlarr.svg',
  qbittorrent: '/icon-qbittorrent.svg',
  radarr: '/icon-radarr.svg',
  recyclarr: '/icon-recyclarr.svg',
  ryot: '/icon-ryot.png',
  seerr: '/icon-seerr.svg',
  shelfmark: '/icon-shelfmark.png',
  shotter: '/icon-shotter.svg',
  sonarr: '/icon-sonarr.svg',
  'stirling-pdf': '/icon-stirling-pdf.svg',
  t3code: '/icon-t3code.svg',
  traefik: '/icon-traefik.svg',
  verdaccio: '/icon-verdaccio.png',
  wireguard: '/icon-wireguard.svg',
  yazio: '/icon-yazio.png',
  zot: '/icon-zot.png',
}

/** A group whose id is not an icon's name, pointed at the icon that is its face. */
const ICON_ALIAS: Record<string, string> = {
  tv: 'jellyfin',
  'app-db': 'postgres',
  cloudflared: 'cloudflare',
  downloads: 'gluetun',
  intercept: 'mitmproxy',
  logging: 'loki',
  monitoring: 'grafana',
  'proton-bridge': 'proton-mail',
  registry: 'zot',
  'wg-easy': 'wireguard',
}

export type ServiceGroup = {
  id: string
  label: string
  /** A path under the app's public root, or null for a monogram. */
  icon: string | null
  /** Row keys, `c:<container>` or `m:<manual pin id>`, in the order given. */
  members: string[]
}

/** The minimum of a row this needs: its key and, for a manual pin, what it builds. */
export type GroupableRow =
  | { kind: 'container'; container: string }
  | { kind: 'manual'; container: string; containers: string[]; engine: boolean }

export function rowKey(r: { kind: 'container' | 'manual'; container: string }): string {
  return `${r.kind === 'container' ? 'c' : 'm'}:${r.container}`
}

function titleCase(id: string): string {
  return id
    .split('-')
    .map((w) => w.charAt(0).toUpperCase() + w.slice(1))
    .join(' ')
}

/** What a module declares about its group (nix/lib/manifest/selection.nix). */
export type GroupFacts = { label: string; icon: string; with?: string | undefined }

/** Module id → its declared group facts (`/export/updates.json`'s `groups`). */
export type Facts = Readonly<Record<string, GroupFacts>>

export function groupLabel(id: string, facts: Facts = {}): string {
  return LABELS[id] ?? facts[id]?.label ?? titleCase(id)
}

/** The engine's own icon first, then the module's declared mark (a file under public/). */
function iconOf(name: string, facts: Facts): string | undefined {
  const own = ICON_FILES[ICON_ALIAS[name] ?? name]
  if (own !== undefined) return own
  const declared = facts[name]?.icon
  return declared === undefined ? undefined : `/${declared}`
}

export function groupIcon(
  id: string,
  members: readonly string[] = [],
  facts: Facts = {},
): string | null {
  const own = iconOf(id, facts)
  if (own !== undefined) return own
  for (const m of members) {
    const hit = iconOf(m.slice(2), facts)
    if (hit !== undefined) return hit
  }
  return null
}

/**
 * Every row into the group it belongs to. Groups keep the order their first
 * member arrives in; the page sorts them by what needs attention.
 */
export function serviceGroups(
  stacks: Record<string, readonly string[]>,
  rows: readonly GroupableRow[],
  facts: Facts = {},
): ServiceGroup[] {
  const owner = new Map<string, string>()
  for (const [stack, members] of Object.entries(stacks)) {
    for (const m of members) owner.set(m, stack)
  }
  const keyOf = (container: string): string => {
    const k = owner.get(container) ?? container
    return FOLD[k] ?? facts[k]?.with ?? k
  }

  const groups = new Map<string, string[]>()
  for (const r of rows) {
    let id: string
    if (r.kind === 'container') id = keyOf(r.container)
    else {
      const built = r.containers[0]
      if (built !== undefined) id = keyOf(built)
      else id = r.engine ? 'daedalus' : keyOf(r.container)
    }
    const members = groups.get(id) ?? []
    members.push(rowKey(r))
    groups.set(id, members)
  }

  return [...groups].map(([id, members]) => ({
    id,
    label: groupLabel(id, facts),
    icon: groupIcon(id, members, facts),
    members,
  }))
}
