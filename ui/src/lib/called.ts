import { jobName } from './jobs'
import { SERVICES } from './services'

// What a person calls a program, from the name the system runs it under (a container or a unit).

/** Programs that are not a service of their own page, by the name they run under. */
const SAID: Record<string, string> = {
  adhoc: 'Started by hand',
  'app-db': 'the databases',
  'app-db-cluster-bootstrap': 'Set up the databases',
  'avahi-daemon': 'Names at home (Avahi)',
  buildkitd: 'BuildKit',
  'calibre-web': 'Calibre-Web',
  cloudflared: 'Cloudflare Tunnel',
  daedalus: 'Daedalus',
  'daedalus-claude-rc': 'Claude, from afar',
  'daedalus-controller': 'Daedalus',
  'daedalus-session-host': 'Sessions of Daedalus',
  'dbus-broker': 'D-Bus',
  fail2ban: 'Fail2ban',
  flaresolverr: 'FlareSolverr',
  'garage-ui': 'Garage console',
  gluetun: 'Gluetun',
  'gluetun-argus': 'Gluetun of argus',
  'immich-machine-learning': 'Immich, finding faces',
  'intel-gpu-exporter': 'Figures of the graphics',
  intercept: 'mitmproxy',
  litellm: 'LiteLLM',
  matrix: 'Matrix',
  'matrix-linkedin': 'LinkedIn bridge',
  'matrix-mcp': 'WhatsApp for Claude',
  'matrix-mcp-linkedin': 'LinkedIn for Claude',
  'matrix-synapse': 'Synapse',
  'matrix-whatsapp': 'WhatsApp bridge',
  'mcp-app-db': 'Databases for Claude',
  'minecraft-monitor': 'Figures of Minecraft',
  myspeed: 'MySpeed',
  'nextcloud-app': 'Nextcloud',
  'nix-daemon': 'Nix',
  'node-exporter': 'Figures of the server',
  nscd: 'Name cache',
  pg: 'PostgreSQL',
  'pihole-ftl': 'Pi-hole',
  'pocket-id': 'Pocket ID',
  'proton-bridge': 'Proton Bridge',
  searxng: 'SearXNG',
  smartd: 'Health of the disks',
  sshd: 'SSH',
  subgen: 'Subgen',
  'wg-easy': 'WireGuard',
  'zfs-zed': 'Events of the disks',
}
const OWN = new Map(SERVICES.map((s) => [s.id, s.name]))

const RULES: [RegExp, (what: string) => string][] = [
  [/^app-db-(.+)-bootstrap$/, (w) => `Database of ${w}`],
  [/^app-(.+)-deploy$/, (w) => `New versions of ${w}`],
  [/^app-(.+)-secrets-bootstrap$/, (w) => `First key of ${w}`],
  [/^daedalus-(?:modules|services)-(.+)-key$/, (w) => `Key of ${w}, for Daedalus`],
  [/^garage-(.+)-bootstrap$/, (w) => `Files of ${w}`],
  [/^(.+)-wg-expiry-reminder$/, (w) => `End of the VPN key, ${w}`],
  [/^mcp-(.+)$/, (w) => `${w} for Claude`],
  [/^(.+)-mcp$/, (w) => `${w} for Claude`],
  [/^(.+)-logs$/, (w) => `Lines of ${w}`],
  [/^(.+)-pgvector$/, (w) => `Vectors of ${w}`],
  [/^(.+)-netns$/, (w) => `Fence of ${w}`],
  [/^(.+)-redis$/, (w) => `Cache of ${w}`],
  [/^(.+)-postgres$/, (w) => `Database of ${w}`],
  [/^(.+)-exporter$/, (w) => `Figures of ${w}`],
  [/^(.+)-image-build$/, (w) => `Build of ${w}`],
]

const known = (id: string): string | undefined => SAID[id] ?? OWN.get(id)

export function called(unit: string): string {
  const id = unit
    .replace(/\.(service|timer)$/, '')
    .replace(/^podman-/, '')
    .replace(/@.*$/, '')
  const session = /^claude-session-([0-9a-f]{8})/.exec(id)
  if (session !== null) return `Claude session ${session[1] ?? ''}`
  const own = known(id)
  if (own !== undefined) return own
  for (const [re, say] of RULES) {
    const what = re.exec(id)?.[1]
    if (what === undefined) continue
    const s = say(part(what))
    return s.charAt(0).toUpperCase() + s.slice(1)
  }
  // An app is called as its own folder is.
  if (id.startsWith('app-')) return id.slice(4)
  // A name podman made up: something that was started by hand.
  if (/^[a-z]+_[a-z]+$/.test(id)) return `Started by hand (${id})`
  return jobName(id)
}

/** What a rule names inside a longer name, which can be one of ours or a database's. */
function part(id: string): string {
  const dashed = id.replaceAll('_', '-')
  return known(dashed) ?? dashed.replaceAll('-', ' ')
}
