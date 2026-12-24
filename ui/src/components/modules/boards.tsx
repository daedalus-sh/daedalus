import {
  type ComponentType,
  type LazyExoticComponent,
  lazy,
  type ReactNode,
  Suspense,
  useState,
} from 'react'
import { cn } from '../../lib/cn'
import { drawnBy } from '../../lib/modules/drawn'
import { nixModulesOf } from '../../lib/modules/manifest'
import {
  inTabOrder,
  type PageFile,
  type PageView,
  pageKey,
  pagesByTab,
  partsOf,
  switchOf,
  type TabPart,
} from '../../lib/modules/pages'
import { moduleById } from '../../lib/modules/registry'
import { ServiceBar, tone } from '../service-bar'
import { ServiceSettingsButton } from '../service-settings'
import { Coming } from '../together'
import { BOX, MONO } from '../tokens'

// The browser half of the module registry: every module's `views` record,
// keyed by the directory the glob found it in.
//
// Lazy, one chunk per module, like the loaders (host/modules.ts): a page
// downloads the views of the module it shows and no other. The chunk loads
// behind the same placeholder the boards' data waits behind, so a first
// visit shows one skeleton for both and a second visit none. What must NOT
// appear in a `view/` tree is a value import of anything under the module's
// `data/` tree — that is the node-builtin graph the client/server split keeps
// out of browser chunks, and host/boundary.test.ts walks every view to make
// sure.

/**
 * A module's views as this file sees them. Each module types its own record
 * precisely (lib/modules/tabs.ts `TabViews`); here the per-tab payload is
 * erased to `never`, which every concrete prop type is assignable FROM, so a
 * precisely-typed record fits without a cast at the export.
 */
type ViewsRecord = Record<string, (props: { data: never }) => ReactNode>

const LOADERS = import.meta.glob<ViewsRecord>('../../modules/*/view/index.tsx', {
  import: 'views',
})

type TabProps = {
  tab: string
  data: { tab: string }
  pages?: readonly string[]
  /** The one service of the tab to draw: no switch then. */
  option?: string
}

// The tabs module pages draw (lib/modules/pages.ts), each module's section
// its own lazy chunk. Found by file name, so a build whose modules bring no
// page finds none. A tab several modules draw shows the category's remaining
// view, then each section in the order the tab lists its nix modules. A page
// that exports `options` shares one switch with the others (lib/modules/pages.ts
// `switchOf`) and is drawn only while one of its options is selected; one that
// names the options it is `beside` is drawn only while one of those is.
const PAGES = pagesByTab(import.meta.glob<PageView>('../../module-pages/*/*.page.tsx'))

/** A part's view: a switch tab's page also gets the option selected. */
type PartView = ComponentType<{ data: unknown; option?: string }>

/** One lazy component per module, and per paged tab, made once: a fresh one per render would remount it. */
const LAZY = new Map<string, LazyExoticComponent<ComponentType<TabProps>>>()

function moduleView(kind: string, tab: string): LazyExoticComponent<ComponentType<TabProps>> {
  const pages = PAGES.get(pageKey(kind, tab))
  if (pages !== undefined) return pagedView(kind, tab, pages)
  const made = LAZY.get(kind)
  if (made !== undefined) return made
  const load = LOADERS[`../../modules/${kind}/view/index.tsx`]
  if (load === undefined) throw new Error(`module ${kind} has no views`)
  const view = lazy(async () => {
    const views = await load()
    return {
      default: function ModuleTab({ tab, data, option }: TabProps) {
        const View = views[tab] as ComponentType<{ data: unknown }> | undefined
        // A payload names a tab the loader resolved from this module's own
        // manifest, so a missing view is a module that shipped a loader without
        // its pair — a bug, and one the tab records should have refused to compile.
        if (View === undefined) throw new Error(`module ${kind} has no view for tab ${tab}`)
        // A view that offers options draws its own switch the way a paged tab does.
        const part = categoryPart(kind, View)
        if (part?.options !== undefined)
          return <TabParts parts={[part]} data={data} only={option} />
        // Rendered as an element, not called: a view is a component and may hold hooks.
        return <View data={data} />
      },
    }
  })
  LAZY.set(kind, view)
  return view
}

/**
 * A tab module pages draw: the category's view of what no page draws yet, if
 * it still has one, then each module's section, all from the one payload.
 * Fragments, like a view's own boards, so the page lays them out as one.
 */
function pagedView(
  kind: string,
  tab: string,
  pages: readonly (PageFile & { load: () => Promise<PageView> })[],
): LazyExoticComponent<ComponentType<TabProps>> {
  const key = `page:${pageKey(kind, tab)}`
  const made = LAZY.get(key)
  if (made !== undefined) return made
  const spec = moduleById(kind)?.tabs.find((t) => t.id === tab)
  const ordered = inTabOrder(pages, spec === undefined ? [] : nixModulesOf(spec))
  const category = LOADERS[`../../modules/${kind}/view/index.tsx`]
  const view = lazy(async () => {
    const [views, sections] = await Promise.all([
      category === undefined ? undefined : category(),
      Promise.all(
        ordered.map(async (p): Promise<TabPart<PartView>> => {
          const page = await p.load()
          return {
            module: p.module,
            View: page.default,
            options: page.options,
            beside: page.beside,
          }
        }),
      ),
    ])
    const rest = categoryPart(kind, views?.[tab])
    const parts = rest === undefined ? sections : [rest, ...sections]
    return {
      default: function PagedTab({ data, pages: on, option }: TabProps) {
        return <TabParts parts={partsOf(parts, on)} data={data} only={option} />
      },
    }
  })
  LAZY.set(key, view)
  return view
}

/**
 * The category's own view of a tab as a part. It goes first, and it yields:
 * an option of its switch (a static `options` on the view, `withOptions` in
 * lib/modules/tabs.ts) that a page also offers is drawn by the page.
 */
function categoryPart(kind: string, view: unknown): TabPart<PartView> | undefined {
  if (view === undefined) return undefined
  const View = view as PartView & { options?: TabPart<PartView>['options'] }
  return { module: kind, View, options: View.options, yields: true }
}

/** Only what a tab says of all its services: each of them has a page of its own. */
export const NO_OPTION = ''

/** The parts of one tab: stacked sections, or one switch over every part's options. */
function TabParts({
  parts,
  data,
  only,
}: {
  parts: readonly TabPart<PartView>[]
  data: unknown
  only?: string | undefined
}) {
  const [selected, select] = useState<string>()
  const bar = switchOf(parts, data, only ?? selected)
  if (bar === null) {
    return (
      <>
        {parts.map(({ module, View }) => (
          <View key={module} data={data} />
        ))}
      </>
    )
  }
  const { current, options, always } = bar
  return (
    <>
      {current !== null && only === undefined && (
        <ServiceBar
          value={current.option}
          onChange={select}
          options={options.map((o) => ({
            ...o,
            dot: o.dot === undefined ? undefined : tone(o.dot),
          }))}
        />
      )}
      {current !== null && only !== NO_OPTION && (
        <current.part.View data={data} option={current.option} />
      )}
      {/* A service's own page has nothing the category says of all of them. */}
      {always
        .filter((p) => !only || p.yields !== true)
        .map(({ module, View }) => (
          <View key={module} data={data} />
        ))}
    </>
  )
}

/** What a module's server function answers with, as the route holds it. */
export type ModulePayload = {
  kind: string
  data: { tab: string }
  off?: true
  /** The modules whose pages ran on the server: a page of one switched off is not drawn. */
  pages?: string[]
}

export function ModuleBoards({
  payload,
  option,
  fallback,
}: {
  payload: ModulePayload
  option?: string | undefined
  /** What shows while the module's views are on their way: the boards' own placeholder. */
  fallback: ReactNode
}) {
  if (payload.off === true) return <OffPanel module={payload.kind} tab={payload.data.tab} />
  const View = moduleView(payload.kind, payload.data.tab)
  return (
    <Suspense
      fallback={
        <>
          <Coming />
          {fallback}
        </>
      }
    >
      <View tab={payload.data.tab} data={payload.data} pages={payload.pages} option={option} />
    </Suspense>
  )
}

/**
 * A tab whose stack is switched off. No loader ran (host/modules.ts), so
 * there are no boards to draw; what the page owes the operator is the fact,
 * and the one control that changes it: a labelled button under the message.
 */
function OffPanel({ module, tab }: { module: string; tab: string }) {
  const spec = moduleById(module)?.tabs.find((t) => t.id === tab)
  const ids = spec === undefined ? drawnBy(module, tab) : nixModulesOf(spec)
  return (
    <div
      className={cn(
        BOX,
        'flex flex-col items-start gap-4 p-6 text-ui text-muted-foreground [overflow-wrap:anywhere] min-[44rem]:items-center min-[44rem]:gap-5 min-[44rem]:px-8 min-[44rem]:py-16 min-[44rem]:text-center',
      )}
    >
      <p className="m-0 max-w-[56ch] min-[44rem]:text-body">
        {ids.map((id, i) => (
          <span key={id}>
            {i > 0 && ', '}
            <span className={MONO}>{id}</span>
          </span>
        ))}{' '}
        {ids.length === 1 ? 'is' : 'are'} switched off: nothing runs, nothing answers, and the data
        stays where it is. Turn it on in settings, then Apply.
      </p>
      <div className="flex-none">
        <ServiceSettingsButton ids={ids} label="Turn on in settings" />
      </div>
    </div>
  )
}
