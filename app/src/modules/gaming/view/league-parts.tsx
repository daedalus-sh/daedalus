import { useState } from 'react'
import { Chip } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { championIcon, itemIcon, profileIcon } from '../../../lib/league/board'

// The small pieces every League board draws: a champion's face, an item, a
// result, a KDA. The pictures come from Riot's public CDNs; one that does
// not load becomes the champion's initial, never a broken glyph.

/** A champion's face, by id; its initial when there is no id or no picture. */
export function ChampIcon({
  id,
  name,
  size = 28,
  dim = false,
}: {
  id: number | null
  name: string | null
  size?: number
  dim?: boolean
}) {
  const [failed, setFailed] = useState(false)
  const box = 'flex-none overflow-hidden rounded-md bg-foreground/[0.06] ring-1 ring-hairline'
  if (id === null || id <= 0 || failed) {
    return (
      <span
        className={cn(box, 'grid place-items-center text-[0.7rem] text-muted-foreground')}
        style={{ width: size, height: size }}
        title={name ?? undefined}
      >
        {(name ?? '?').charAt(0)}
      </span>
    )
  }
  return (
    <img
      className={cn(box, dim && 'opacity-40 grayscale')}
      src={championIcon(id)}
      alt={name ?? ''}
      title={name ?? undefined}
      width={size}
      height={size}
      loading="lazy"
      onError={() => setFailed(true)}
    />
  )
}

/** The summoner's profile icon, round. */
export function ProfileIcon({ id, size = 44 }: { id: number | null; size?: number }) {
  const [failed, setFailed] = useState(false)
  if (id === null || failed) return null
  return (
    <img
      className="flex-none rounded-full ring-1 ring-hairline"
      src={profileIcon(id)}
      alt=""
      width={size}
      height={size}
      onError={() => setFailed(true)}
    />
  )
}

/** A row of item slots; an empty slot keeps its place. */
export function Items({ ids, patch }: { ids: number[]; patch: string | null }) {
  return (
    <span className="inline-flex gap-0.5">
      {ids.map((id, i) => (
        // Slots, not items: the same item twice is two slots.
        // biome-ignore lint/suspicious/noArrayIndexKey: a slot is its place
        <ItemSlot key={i} id={id} patch={patch} />
      ))}
    </span>
  )
}

function ItemSlot({ id, patch }: { id: number; patch: string | null }) {
  const [failed, setFailed] = useState(false)
  const box = 'size-[22px] flex-none rounded-[4px] bg-foreground/[0.06] ring-1 ring-hairline'
  if (id === 0 || patch === null || failed) return <span className={box} />
  return (
    <img
      className={box}
      src={itemIcon(id, patch)}
      alt=""
      width={22}
      height={22}
      loading="lazy"
      onError={() => setFailed(true)}
    />
  )
}

/** Victory or defeat, as the client says it. */
export function Result({ result }: { result: 'win' | 'loss' | null | string }) {
  if (result === 'win') return <Chip tone="info">Victory</Chip>
  if (result === 'loss') return <Chip tone="bad">Defeat</Chip>
  return <Chip>—</Chip>
}

/** (K + A) / D, "Perfect" with no deaths. */
export function kda(k: number | null, d: number | null, a: number | null): string {
  if (k === null || d === null || a === null) return '—'
  if (d === 0) return 'Perfect'
  return ((k + a) / d).toFixed(2)
}

/** "7 / 2 / 9" with its ratio under it. */
export function KdaCell({ k, d, a }: { k: number | null; d: number | null; a: number | null }) {
  return (
    <span className="flex flex-col items-end leading-tight">
      <span className="tabular-nums">
        {k ?? '—'} / <span className="text-(--danger)">{d ?? '—'}</span> / {a ?? '—'}
      </span>
      <span className="text-[0.7rem] text-muted-foreground tabular-nums">{kda(k, d, a)} KDA</span>
    </span>
  )
}

/** The phases of the client, in words. */
export const PHASE: Record<string, string> = {
  None: 'In the client',
  Lobby: 'In a lobby',
  Matchmaking: 'In queue',
  ReadyCheck: 'Match found',
  ChampSelect: 'Champion select',
  GameStart: 'Loading',
  InProgress: 'In game',
  Reconnect: 'Reconnecting',
  WaitingForStats: 'Waiting for stats',
  PreEndOfGame: 'Game over',
  EndOfGame: 'Game over',
}
