// Home › Files: Nextcloud's serverinfo, read through its module's declared
// call (../calls.nix), which answers nearly everything in one.
//
// The share breakdown is the part worth having: a link share with no
// password is a URL that opens the file for anyone holding it, and the count
// of those is a real fact about this box rather than a statistic.
//
// Nextcloud reports four segments against GitHub's three: the comparison
// walks the longer side, so the fourth is a tiebreak.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'home.files.nextcloud'

type Info = {
  ocs?: {
    data?: {
      nextcloud?: {
        system?: { version?: string; freespace?: number; 'memcache.distributed'?: string }
        storage?: {
          num_users?: number
          num_disabled_users?: number
          num_files?: number
          num_storages?: number
        }
        shares?: {
          num_shares?: number
          num_shares_link?: number
          num_shares_link_no_password?: number
          num_shares_user?: number
          num_shares_groups?: number
          num_shares_mail?: number
        }
      }
      server?: {
        php?: { version?: string; opcache?: { opcache_statistics?: { opcache_hit_rate?: number } } }
        database?: { type?: string; version?: string; size?: string | number }
      }
      activeUsers?: {
        last5minutes?: number
        last1hour?: number
        last24hours?: number
        last7days?: number
      }
    }
  }
}

export async function load(call: ModuleCall, meta: PageMeta) {
  const body = (await call('info')) as Info | null
  const d = body?.ocs?.data
  const nc = d?.nextcloud
  const size = d?.server?.database?.size
  const dbSize = size === undefined ? null : Number(size)

  const version = nc?.system?.version ?? null

  return {
    version,
    gap: meta.owned ? meta.emptyGap : await meta.gap('nextcloud', version),
    freeBytes: nc?.system?.freespace ?? null,
    numFiles: nc?.storage?.num_files ?? null,
    storages: nc?.storage?.num_storages ?? null,
    users: {
      total: nc?.storage?.num_users ?? null,
      disabled: nc?.storage?.num_disabled_users ?? null,
    },
    shares: {
      total: nc?.shares?.num_shares ?? null,
      link: nc?.shares?.num_shares_link ?? null,
      linkNoPassword: nc?.shares?.num_shares_link_no_password ?? null,
      user: nc?.shares?.num_shares_user ?? null,
      group: nc?.shares?.num_shares_groups ?? null,
      mail: nc?.shares?.num_shares_mail ?? null,
    },
    active: {
      m5: d?.activeUsers?.last5minutes ?? null,
      h1: d?.activeUsers?.last1hour ?? null,
      d1: d?.activeUsers?.last24hours ?? null,
      d7: d?.activeUsers?.last7days ?? null,
    },
    db: {
      type: d?.server?.database?.type ?? null,
      // "PostgreSQL 18.4 on x86_64-pc-linux-musl, compiled by …": the first
      // two words are the answer and the rest is a build banner.
      version: (d?.server?.database?.version ?? '').split(' ').slice(0, 2).join(' ') || null,
      sizeBytes: dbSize === null || Number.isNaN(dbSize) ? null : dbSize,
    },
    php: {
      version: d?.server?.php?.version ?? null,
      opcacheHitRate: d?.server?.php?.opcache?.opcache_statistics?.opcache_hit_rate ?? null,
    },
    cache: nc?.system?.['memcache.distributed'] ?? null,
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
