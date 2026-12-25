import { Link } from '@tanstack/react-router'
import type { ReactNode } from 'react'
import { cn } from '../lib/cn'
import { type Tone, toneStyle } from '../lib/tone'
import { OS_MARK } from './machine-head'
import { SEGMENT_ITEM, SEGMENT_ITEM_ON, SEGMENT_TRACK } from './tokens'

// One control over several machines, for Server › AI: each item says where it links, its mark, and
// a dot only where a machine differs from the rest.

/** The box's own mark: it runs NixOS whatever the node OS table says. */
export const BOX_MARK = { src: '/icon-nixos.svg', invert: false }

/** Where an item goes. Every picker today lives on a category page. */
export type MachineLink = {
  to: '/c/$category'
  params: { category: string }
  search: Record<string, string | undefined>
}

export type MachineItem = {
  /** Unique within the picker. */
  key: string
  label: string
  /** An OS name from OS_MARK, or 'box' for this box's NixOS mark. */
  os: string
  selected: boolean
  link: MachineLink
  /** A short qualifier after the name, muted ("Lemonade" when a machine runs two). */
  sub?: string
  /** A small figure after the name (Claude sessions on System). Hidden when 0 or absent. */
  count?: number | null
  /** A status dot — pass it only for a machine that differs from the norm. */
  dot?: Tone | null
  /** Hover text for the item. */
  title?: string
}

// The control, then — under it, never crammed beside it — the picked machine's
// one muted line, which wraps safely at any width.
const ROW = 'mb-4 flex min-w-0 flex-col items-start gap-2'
const COUNT = 'text-note text-muted-foreground tabular-nums'
const DOT = 'inline-block size-1.5 flex-none rounded-full bg-(--tone)'

export function MachineSwitcher({
  items,
  label = 'Computer',
  identity,
  className,
}: {
  items: MachineItem[]
  /** The nav's accessible name. */
  label?: string
  /** The picked machine's one-line description, under the control. */
  identity?: ReactNode
  className?: string
}) {
  return (
    <nav aria-label={label} className={cn(ROW, className)}>
      {/* On a phone the track scrolls sideways; its right edge fades so a name
          cut there reads as "more this way", and each item snaps whole. */}
      <div
        className={cn(
          SEGMENT_TRACK,
          'snap-x overflow-x-auto max-[40rem]:[mask-image:linear-gradient(to_right,black_calc(100%-1.75rem),transparent)] max-[40rem]:pr-8',
        )}
      >
        {items.map((it) => {
          const mark = it.os === 'box' ? BOX_MARK : OS_MARK[it.os]
          return (
            <Link
              key={it.key}
              to={it.link.to}
              params={it.link.params}
              search={it.link.search}
              resetScroll={false}
              aria-current={it.selected ? 'page' : undefined}
              title={it.title}
              className={cn(
                SEGMENT_ITEM,
                'snap-start max-[40rem]:min-h-10',
                it.selected && SEGMENT_ITEM_ON,
              )}
            >
              {mark !== undefined && (
                <img
                  src={mark.src}
                  alt=""
                  width={14}
                  height={14}
                  className={cn('size-3.5', mark.invert && 'dark:invert')}
                />
              )}
              {it.label}
              {it.sub !== undefined && <span className="text-muted-foreground">{it.sub}</span>}
              {it.count != null && it.count > 0 && <span className={COUNT}>{it.count}</span>}
              {it.dot != null && (
                <span aria-hidden="true" className={DOT} style={toneStyle(it.dot)} />
              )}
            </Link>
          )
        })}
      </div>
      {identity !== undefined && (
        <div className="min-h-5 w-full min-w-0 text-ui text-muted-foreground">{identity}</div>
      )}
    </nav>
  )
}
