// The category page's chrome around its boards: the tab bar with its health
// dots, the placeholder while boards stream in, and a node's head strip.

import { useLoaderData } from '@tanstack/react-router'
import type { AccessorySystemData } from '../lib/dashboard/accessory-system'
import type { NodeSystemData } from '../lib/dashboard/node-system'
import { nixModulesOf, type PageSpec } from '../lib/modules/manifest'
import type { TabStatus } from '../lib/operation-types'
import { MachineHead } from '../modules/system/view/node'
import { WatchHead } from '../modules/system/view/node/watch'
import { GuardedAwait } from './error'
import { ServiceSettingsButton } from './service-settings'
import { BoardsSkeleton, HeadStripSkeleton, ServiceHeadSkeleton } from './skeleton'
import { TabBar } from './tabs'
import { Dot } from './viz'

/**
 * The sub-tab row, optionally wearing each tab's status.
 */
export function TabNav({
  spec,
  category,
  tab,
  status,
}: {
  spec: PageSpec
  category: string
  tab: string
  status: TabStatus | null
}) {
  // The rail's copy of the manifest (lib/modules/active.ts), read from the
  // root loader so the tabs say what the server decided before their boards
  // could: which tabs this box offers, which are switched off (an off tab
  // never fetches its boards), and what a branded tab is called here.
  const offered = useLoaderData({
    from: '__root__',
    select: (d) => d.modules?.find((m) => m.id === spec.id)?.tabs,
  })
  const tabs = offered ?? spec.tabs
  const off = new Set(tabs.filter((t) => t.off === true).map((t) => t.id))
  const current = spec.tabs.find((t) => t.id === tab)
  const fronts = current === undefined ? [] : nixModulesOf(current)

  return (
    <TabBar
      tabs={tabs.map((t) => {
        const up = status?.[t.id] ?? null
        const isOff = off.has(t.id)
        return {
          id: t.id,
          label: t.label,
          muted: isOff,
          // A dot only where something is wrong: fine and switched off need none.
          extra:
            up === false && !isOff ? (
              <Dot
                state="bad"
                label="not answering"
                title="Nothing has answered in the last few minutes"
              />
            ) : undefined,
        }
      })}
      active={tab}
      linkTo={(id) => ({ to: '/c/$category', params: { category }, search: { tab: id } })}
      trailing={<ServiceSettingsButton ids={fronts} />}
    />
  )
}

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

  return (
    <>
      {t?.head !== false && <ServiceHeadSkeleton />}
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
