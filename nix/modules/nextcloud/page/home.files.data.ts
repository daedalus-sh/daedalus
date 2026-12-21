// Home › Files: Nextcloud's serverinfo, which answers nearly everything in
// one. It is the controller's (`home.files.nextcloud`: the modules reader,
// through the module's declared call in ../calls.nix): it fills each field
// this leaves as an unanswered read leaves it, the release gap included.
// 6.1.6 removed the page's read.
//
// The share breakdown is the part worth having: a link share with no
// password is a URL that opens the file for anyone holding it, and the count
// of those is a real fact about this box rather than a statistic.

import type { ModuleCall, PageMeta } from '@daedalus/ui/lib/modules/pages'

export const input = 'home.files.nextcloud'

const none = null as number | null
const text = null as string | null

export async function load(_call: ModuleCall, meta: PageMeta) {
  return {
    version: text,
    gap: meta.emptyGap,
    freeBytes: none,
    numFiles: none,
    storages: none,
    users: { total: none, disabled: none },
    shares: { total: none, link: none, linkNoPassword: none, user: none, group: none, mail: none },
    active: { m5: none, h1: none, d1: none, d7: none },
    db: { type: text, version: text, sizeBytes: none },
    php: { version: text, opcacheHitRate: none },
    cache: text,
  }
}

/** The slice this file answers, for its view. */
export type Data = Awaited<ReturnType<typeof load>>
