import { useCallback, useMemo } from 'react'
import type { Owner } from '../../host/controller/generated'
import { markOf } from '../../lib/marks'
import { useRuns } from './reads'

/** Addresses that are not called after what answers them. */
const CALLED: Record<string, string> = {
  calibre: 'calibre-web',
  chat: 'open-webui',
  'daedalus-app': 'daedalus',
  'factorio-admin': 'factorio',
  hc: 'healthchecks',
  health: 'getbased',
  'health-kb': 'getbased',
  'health-library': 'getbased',
  'health-sync': 'getbased',
  hooks: 'daedalus',
  id: 'pocket-id',
  speed: 'myspeed',
  mitm: 'intercept',
  s3: 'garage',
  status: 'gatus',
  t3: 't3code',
}
/** Several services of one module, each with a mark of its own. */
const OWN_MARK =
  /^(bazarr|flaresolverr|jellyfin|nzbget|prowlarr|qbittorrent|radarr|recyclarr|shelfmark|sonarr|grafana|prometheus|lemonade)/

export type Who = { name: string; owner: Owner | null }

/** The picture of one program: its own mark before that of the module that holds it. */
export function ownerOf(name: string, owner: Owner | null): Owner | null {
  if (owner?.kind === 'app') return owner
  const id = name.replace(/\.service$/, '').replace(/^podman-/, '')
  // "getbased-kb" and "nextcloud-ffmpeg" are parts of what their first words name.
  const words = id.split('-')
  for (let n = words.length; n > 0; n--) {
    if (n < words.length && owner !== null) break
    const own = words.slice(0, n).join('-')
    if (own !== 'daedalus' && markOf(own) !== null) return { kind: 'module', id: own, name: own }
  }
  return id === 'claude-code'
    ? { kind: 'module', id: 'claude', name: 'Claude' }
    : id === 'daedalus' || owner?.kind === 'daedalus'
      ? { kind: 'app', id: 'daedalus', name: 'Daedalus' }
      : owner
}

/** What answers at an address, or runs in a container: whose it is, and what it is called. */
export function useAddress(): (name: string) => Who {
  const runs = useRuns().value?.runs
  const owners = useMemo(() => {
    const by = new Map<string, Owner>()
    for (const r of runs ?? []) if (r.owner !== null) by.set(r.owner.id, r.owner)
    return by
  }, [runs])
  return useCallback(
    (host) => {
      const label = (host.split('.')[0] ?? host).replace(/^app-/, '')
      const id = CALLED[label] ?? label
      const mark = OWN_MARK.exec(id)?.[1]
      return {
        name: label,
        owner:
          id === 'daedalus'
            ? { kind: 'app', id, name: 'Daedalus' }
            : (owners.get(id) ??
              (mark === undefined ? null : { kind: 'module', id: mark, name: mark })),
      }
    },
    [owners],
  )
}
