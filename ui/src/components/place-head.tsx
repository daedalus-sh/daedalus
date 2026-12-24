import { Link } from '@tanstack/react-router'
import { ChevronLeftIcon, ChevronRightIcon } from 'lucide-react'
import { Fragment, type ReactNode, useMemo } from 'react'
import { type Page, pagesOf, placeOf } from '../lib/places'
import { Crumbs, PageHead } from './page'
import { ServiceSettingsButton } from './service-settings'
import { ItemRows } from './shell/item-rows'
import { type At, openOf } from './shell/open'
import { useDown, useModules } from './tab-status'
import { TabBar } from './tabs'
import { isAlone, useOwn } from './this-computer/own'
import { Dot } from './viz'

type Rest = {
  /** The page's actions, right of the title. */
  aside?: ReactNode
  /** A picture beside the whole head. */
  mark?: ReactNode
  /** The line under the title: how it is. */
  children?: ReactNode
}

const useOpenAt = (at: At) => {
  const modules = useModules()
  const alone = isAlone(useOwn())
  const key = JSON.stringify(at)
  // biome-ignore lint/correctness/useExhaustiveDependencies: `key` is what `at` says.
  return useMemo(() => openOf(at, modules, alone), [key, modules, alone])
}

/** The way up, from the map: `‹ Server`. */
export function WayUp({ at }: { at: At }) {
  const { up } = useOpenAt(at)
  if (up.length === 0) return null
  return (
    <Crumbs>
      {up.map((u, i) => (
        <Fragment key={u.label}>
          {i > 0 && <ChevronRightIcon aria-hidden="true" className="text-faint" />}
          <Link {...u.to} activeProps={{}}>
            {i === 0 && <ChevronLeftIcon aria-hidden="true" />}
            {u.label}
          </Link>
        </Fragment>
      ))}
    </Crumbs>
  )
}

/** What is inside the open thing, on its first page of a phone. */
export function Inside({ at }: { at: At }) {
  const open = useOpenAt(at)
  if (!open.root || open.thing === null) return null
  return <ItemRows rows={open.thing.rows} />
}

/**
 * The head of a page inside a thing, an app or a machine: the way up, the item's name, or the
 * thing's own on its first page.
 */
export function ThingHead({ at, title, aside, children }: Rest & { at: At; title?: ReactNode }) {
  const open = useOpenAt(at)
  return (
    <>
      <WayUp at={at} />
      <PageHead title={title ?? open.title} sub={!open.root} aside={aside}>
        {children}
      </PageHead>
      <Inside at={at} />
    </>
  )
}

/**
 * The head of a page of the map: the way up, the item's name, its settings, and the row of the
 * item's pages. `page` is the page's key (lib/places.ts), from the route's own data, so the head and
 * what is under it change together. `sub` names a page under that one.
 */
export function PlaceHead({
  page,
  sub,
  aside,
  mark,
  everything,
  children,
}: Rest & { page: string; sub?: string; everything?: boolean }) {
  const modules = useModules()
  const at: At = { kind: 'page', key: page, ...(sub === undefined ? {} : { sub }) }
  const open = useOpenAt(at)
  const pages = useMemo(() => pagesOf(placeOf(page)[1], modules), [page, modules])
  const down = useDown(pages, modules)
  const fronts = sub === undefined ? (pages.find((p) => p.key === page)?.fronts ?? []) : []
  const byKey = new Map(pages.map((p): [string, Page] => [p.key, p]))
  const first = open.up.length === 0
  return (
    <>
      <WayUp at={at} />
      <PageHead
        title={open.title}
        sub={!first}
        place={first}
        mark={mark}
        everything={everything}
        aside={
          aside === undefined && fronts.length === 0 ? undefined : (
            <>
              {aside}
              <ServiceSettingsButton ids={fronts} />
            </>
          )
        }
      >
        {children}
      </PageHead>
      {sub === undefined && pages.length > 1 && (
        <TabBar
          tabs={pages.map((p) => ({
            id: p.key,
            label: p.label,
            muted: p.off === true,
            extra: down([p]) ? (
              <Dot state="bad" label="not answering" title="Nothing answered in the last minutes" />
            ) : undefined,
          }))}
          active={page}
          linkTo={(key) => byKey.get(key)?.to ?? { to: '/' }}
        />
      )}
      <Inside at={at} />
    </>
  )
}
