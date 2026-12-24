import { Link } from '@tanstack/react-router'
import { AppWindow, Clapperboard, Gamepad2, Hammer, type LucideIcon } from 'lucide-react'
import { useState } from 'react'
import type { Scene } from '../../host/controller/generated'
import { client } from '../../lib/client'
import { ownerTo } from '../../lib/home'
import { fetchScreenFn } from '../../server/modules'
import { useNow, usePoll } from '../poll'
import { useModules } from '../tab-status'
import { useWait } from '../together'
import { Dot, Section } from '../viz'
import { usePlaying } from './reads'
import { Face } from './rows'

const ICON: Record<Scene['kind'], LucideIcon> = {
  game: Gamepad2,
  film: Clapperboard,
  players: Gamepad2,
  work: Hammer,
}

/** What is on at home: a game, a film, people on a server, work under way. Nothing when nothing is. */
export function Now() {
  const { value, failed } = usePlaying()
  useWait(value === null && !failed)
  if (value === null || value.now.length === 0) return null
  return (
    <Section title="Now" place="home#Playing now">
      <ul className="m-0 grid list-none grid-cols-4 gap-5 p-0 @max-[48rem]/page:grid-cols-2 @max-[48rem]/page:gap-x-3 @max-[48rem]/page:gap-y-4.5">
        {value.now.map((s) => (
          <Tile key={`${s.kind} ${s.name} ${s.screen ?? ''} ${String(s.since)}`} scene={s} />
        ))}
      </ul>
    </Section>
  )
}

/** The newest picture of a game's window, every five seconds. */
function useScreen(s: Scene): string | null {
  const [shot, setShot] = useState<{ at: string; src: string } | null>(null)
  const node = s.screen
  const integration = s.owner?.id
  const read = async () => {
    if (node === null || integration === undefined) return
    const next = await fetchScreenFn({
      data: { node, integration, since: shot?.at ?? null },
    }).catch(() => null)
    if (next !== null) setShot(next)
  }
  usePoll(read, shot === null ? 1_000 : 5_000, node !== null)
  return shot?.src ?? null
}

function Tile({ scene: s }: { scene: Scene }) {
  const modules = useModules()
  const screen = useScreen(s)
  const now = useNow(s.kind === 'work')
  const [bad, setBad] = useState<string | null>(null)
  const page =
    s.page !== null && s.owner !== null
      ? client.picture(`deploy-shot/${s.owner.id}?v=${s.page}`)
      : null
  const src = screen ?? s.picture ?? page
  const to = ownerTo(s.owner, modules)
  const inner = (
    <>
      <span className="relative block h-[206px] overflow-hidden rounded-xl bg-raised after:absolute after:inset-0 after:rounded-[inherit] after:shadow-[inset_0_0_0_1px_var(--rim)] @max-[48rem]/page:aspect-4/3 @max-[48rem]/page:h-auto @max-[48rem]/page:group-first/now:aspect-video">
        {src !== null && src !== bad ? (
          <img
            src={src}
            alt=""
            onError={() => setBad(src)}
            className={`absolute inset-0 size-full object-cover ${s.kind === 'work' ? 'object-top' : ''}`}
          />
        ) : (
          <span className="absolute inset-0 grid place-items-center">
            <Face owner={s.owner} icon={ICON[s.kind] ?? AppWindow} size={88} />
          </span>
        )}
        {s.done !== null && (
          <span className="absolute inset-x-3.5 bottom-3.5 z-1 h-1 overflow-hidden rounded-full bg-white/35">
            <span
              className="block h-full rounded-full bg-white"
              style={{ width: `${String(Math.round(s.done * 100))}%` }}
            />
          </span>
        )}
      </span>
      <b className="mt-2.5 block truncate font-semibold text-body">{s.name}</b>
      <span className="flex items-center gap-2 text-muted-foreground text-ui">
        {s.kind === 'work' && <Dot state="run" />}
        <span className="truncate">
          {s.says}
          {s.kind === 'work' && s.since !== null && now !== null && (
            <>, {Math.max(1, Math.round((now / 1000 - s.since) / 60))} min</>
          )}
        </span>
      </span>
    </>
  )
  const box = 'block min-w-0 text-foreground no-underline hover:no-underline'
  return (
    <li className="group/now min-w-0 first:col-span-2">
      {to === null ? (
        <div className={box}>{inner}</div>
      ) : (
        <Link {...to} className={box}>
          {inner}
        </Link>
      )}
    </li>
  )
}
