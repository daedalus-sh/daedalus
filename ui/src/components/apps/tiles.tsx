import { Link, type NavigateOptions } from '@tanstack/react-router'
import { ArrowUpRightIcon, BoxIcon } from 'lucide-react'
import { type ReactNode, useState } from 'react'
import type { Says } from '../../lib/app-groups'
import { markOf } from '../../lib/marks'
import type { Service } from '../../lib/services'
import { Face } from '../home/rows'
import { IconTile } from '../icon-tile'
import { TILE } from '../tokens'
import { Dot } from '../viz'

export function State({ says }: { says: Says }) {
  return (
    <span className="flex min-w-0 items-center gap-2 text-muted-foreground text-ui">
      {says.dot !== null && <Dot state={says.dot} />}
      <span className="truncate">{says.says}</span>
    </span>
  )
}

export function ServiceFace({ s, size }: { s: Service; size: number }) {
  const mark = markOf(s.id, s.logo)
  if (mark === null) return <Face icon={BoxIcon} size={size} />
  return <IconTile src={mark} size={size} />
}

/** Opens the app itself; the rest of its tile is its page here. */
function Go({ href, name, className }: { href: string; name: string; className: string }) {
  return (
    <a
      href={href}
      target="_blank"
      rel="noreferrer"
      aria-label={`Open ${name}`}
      title={`Open ${name}`}
      className={`z-2 grid size-8 place-items-center rounded-full bg-card text-foreground opacity-0 shadow-[0_0_0_1px_var(--rim)] transition-opacity duration-[120ms] hover:bg-raised focus-visible:opacity-100 group-focus-within/tile:opacity-100 group-hover/tile:opacity-100 [@media(hover:none)]:hidden ${className}`}
    >
      <ArrowUpRightIcon className="size-4" />
    </a>
  )
}

/** One of your own: what it looks like, its name, and how it is where that is worth a word. */
export function PictureTile({
  to,
  name,
  picture,
  face,
  says,
  href,
}: {
  to: NavigateOptions
  name: string
  picture: string | null
  face: (size: number) => ReactNode
  says: Says | null
  href: string | null
}) {
  const [bad, setBad] = useState(false)
  return (
    <li className="group/tile relative min-w-0">
      <Link
        {...to}
        activeProps={{}}
        className="group/pic block rounded-xl text-foreground no-underline hover:no-underline"
      >
        <span className="relative grid aspect-16/10 place-items-center overflow-hidden rounded-xl bg-raised after:absolute after:inset-0 after:rounded-[inherit] after:transition-colors after:duration-[120ms] group-hover/pic:after:bg-foreground/4 group-active/pic:after:bg-foreground/8 after:shadow-[inset_0_0_0_1px_var(--rim)]">
          {picture === null || bad ? (
            face(64)
          ) : (
            <img
              src={picture}
              alt=""
              loading="lazy"
              decoding="async"
              onError={() => setBad(true)}
              className="absolute inset-0 size-full object-cover object-top"
            />
          )}
        </span>
        <span className="flex min-h-11 min-w-0 items-center gap-2.5 pt-1 max-rail:gap-2">
          {face(24)}
          {/* The word goes under a name it leaves no room for. */}
          <span className="flex min-w-0 flex-1 flex-wrap items-center justify-between gap-x-2.5">
            <b className="max-w-full truncate font-semibold text-body">{name}</b>
            {says !== null && <State says={says} />}
          </span>
        </span>
      </Link>
      {href !== null && <Go href={href} name={name} className="absolute top-2 right-2" />}
    </li>
  )
}

/** A service: its icon, its name, and how it is or what it is. */
export function MiniTile({
  to,
  s,
  line,
  says,
  href,
}: {
  to: NavigateOptions
  s: Service
  line: string
  says: Says | null
  href: string | null
}) {
  return (
    <li className="group/tile relative min-w-0">
      <Link {...to} activeProps={{}} className={TILE}>
        <ServiceFace s={s} size={40} />
        <span className="min-w-0 flex-1">
          <b className="block truncate font-semibold leading-5">{s.name}</b>
          {says !== null ? (
            <State says={says} />
          ) : (
            line !== '' && (
              <span className="block truncate text-muted-foreground text-ui">{line}</span>
            )
          )}
        </span>
      </Link>
      {href !== null && (
        <Go href={href} name={s.name} className="absolute top-1/2 right-3 -translate-y-1/2" />
      )}
    </li>
  )
}
