import { useState } from 'react'
import type { Owner, Scene } from '../../host/controller/generated'
import { usePlaying } from '../home/reads'

/** What goes on in it this minute, if anything does. */
export function useScene(owner: Owner | null): Scene | null {
  const { value } = usePlaying()
  if (owner === null) return null
  return value?.now.find((s) => s.owner?.kind === owner.kind && s.owner.id === owner.id) ?? null
}

/** A picture beside a hero, its words under it, and how far it is. */
export function Picture({
  src,
  name,
  says,
  done = null,
  href,
}: {
  src: string | null
  name?: string
  says?: string
  /** From 0 to 1. */
  done?: number | null
  href?: string
}) {
  const [bad, setBad] = useState<string | null>(null)
  if (src === null || src === bad) return null
  const box = (
    <>
      <span className="relative block aspect-16/10 overflow-hidden rounded-xl bg-raised after:absolute after:inset-0 after:rounded-[inherit] after:shadow-[inset_0_0_0_1px_var(--rim)]">
        <img
          src={src}
          alt=""
          onError={() => setBad(src)}
          className="absolute inset-0 size-full object-cover object-top"
        />
        {done !== null && (
          <span className="absolute inset-x-3.5 bottom-3.5 z-1 h-1 overflow-hidden rounded-full bg-white/35">
            <span
              className="block h-full rounded-full bg-white"
              style={{ width: `${String(Math.round(done * 100))}%` }}
            />
          </span>
        )}
      </span>
      {name !== undefined && (
        <span className="mt-2.5 flex min-w-0 items-baseline gap-2">
          <b className="truncate font-semibold">{name}</b>
          {says !== undefined && (
            <span className="min-w-0 truncate text-muted-foreground text-ui">{says}</span>
          )}
        </span>
      )}
    </>
  )
  return href === undefined ? (
    <div>{box}</div>
  ) : (
    <a
      href={href}
      target="_blank"
      rel="noreferrer"
      aria-label={name === undefined ? 'Open it' : undefined}
      title="Open it"
      className="block text-foreground no-underline hover:no-underline"
    >
      {box}
    </a>
  )
}
