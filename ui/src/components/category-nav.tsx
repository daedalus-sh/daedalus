// The category page's chrome around its boards: the placeholder while boards stream in, and a node's head strip.

import type { AccessorySystemData } from '../lib/dashboard/accessory-system'
import type { NodeSystemData } from '../lib/dashboard/node-system'
import type { PageSpec } from '../lib/modules/manifest'
import { MachineHead } from '../modules/system/view/node'
import { WatchHead } from '../modules/system/view/node/watch'
import { GuardedAwait } from './error'
import { useFolds } from './parts/host'
import { BoardsSkeleton, HeadStripSkeleton, ServiceHeadSkeleton } from './skeleton'

/**
 * The service header and the grid, sized to the page that is arriving.
 *
 * Sized per TAB where a tab says so: the module's own spans describe its
 * default tab, and a sibling laid out differently would reflow on arrival.
 *
 * The header is the same argument one level up. Almost every tab opens with
 * one, and without a placeholder for it the boards render at the top of the
 * page and are then pushed down by its height the instant the loader resolves.
 * `head: false` is the honest opt-out for the tabs whose subject is not a
 * service — see `TabSpec.head`.
 */
export function BoardsPlaceholder({ spec, tab }: { spec: PageSpec; tab: string }) {
  const t = spec.tabs.find((x) => x.id === tab)
  // Where the head folds into the page's last block, nothing stands here for it.
  const folds = useFolds()

  return (
    <>
      {t?.head !== false && !folds && <ServiceHeadSkeleton />}
      <BoardsSkeleton spans={t?.boardSpans ?? spec.boardSpans} />
    </>
  )
}

/** The node's head strip, behind a skeleton of its own size while the agent answers. */
export function NodeHead({
  promise,
  resetKey,
}: {
  promise: Promise<NodeSystemData | null> | null
  resetKey: string
}) {
  if (promise === null) return null
  return (
    <GuardedAwait
      resetKey={resetKey}
      slot="head"
      promise={promise}
      fallback={<HeadStripSkeleton />}
    >
      {(d) => (d === null ? null : <MachineHead d={d} />)}
    </GuardedAwait>
  )
}

/** A watch's head strip, in the same slot: its phone answers for it. */
export function AccessoryHead({
  promise,
  resetKey,
}: {
  promise: Promise<AccessorySystemData | null>
  resetKey: string
}) {
  return (
    <GuardedAwait
      resetKey={resetKey}
      slot="head"
      promise={promise}
      fallback={<HeadStripSkeleton />}
    >
      {(d) => (d === null ? null : <WatchHead d={d} />)}
    </GuardedAwait>
  )
}
