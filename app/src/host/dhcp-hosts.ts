import { readFile } from 'node:fs/promises'
import { env } from './env'

// The household's own reservations (the encrypted dhcp-hostsfile, which the
// network page reads a copy of at DHCP_HOSTS_PATH): a MAC that file names is
// theirs to name, so the box writes no line for it and Settings › Machines
// says the name in effect is theirs (lib/repo/nodes.ts `namedByHousehold`).
// The lines themselves are the controller's since wave 6.3.6: it renders one
// `dhcp-host` line per approved machine and hands them to the root helper's
// `nodes-dhcp` (agent/src/service/machines_owner/tail.rs `publish_dhcp`).

const MAC_RE = /^([0-9a-f]{2}:){5}[0-9a-f]{2}$/

/** The MACs a dnsmasq hostsfile names, lowercased; comments and blanks skipped. */
export function macsOf(text: string): Set<string> {
  const out = new Set<string>()
  for (const raw of text.split('\n')) {
    const line = raw.trim()
    if (line === '' || line.startsWith('#')) continue
    for (const field of line.split(',')) {
      const f = field.trim().toLowerCase()
      if (MAC_RE.test(f)) out.add(f)
    }
  }
  return out
}

/** The household reservations' MACs; empty when there is no file to read. */
export async function householdMacs(): Promise<Set<string>> {
  try {
    return macsOf(await readFile(env.get('DHCP_HOSTS_PATH') ?? '/dhcp/hosts', 'utf8'))
  } catch {
    return new Set()
  }
}
