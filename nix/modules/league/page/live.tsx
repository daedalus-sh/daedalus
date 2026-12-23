import { Ago } from '@daedalus/ui/components/ago'
import { NUM_CELL } from '@daedalus/ui/components/modules/parts'
import {
  CELL_NAME,
  CELL_SUB,
  TABLE,
  TABLE_HEAD,
  TABLE_ROW_DENSE,
} from '@daedalus/ui/components/table'
import { CAPTION, MONO } from '@daedalus/ui/components/tokens'
import { Board, Chip, Measures } from '@daedalus/ui/components/viz'
import { compact, duration, num } from '@daedalus/ui/lib/format'
import { ChampIcon, Items, KdaCell } from './parts'
import type { LivePlayer, LiveSummary, LiveTeam } from './summary'

// The game being played, from the game's own API, read every second: both
// teams as the scoreboard (Tab) shows them, the active player's champion,
// and the game's event feed.

export function LiveBoards({
  live,
  at,
  champions,
  patch,
}: {
  live: LiveSummary
  at: string | null
  champions: Record<number, string>
  patch: string | null
}) {
  const mine = live.me.team
  const order = Object.entries(live.teams).sort(
    ([a], [b]) => Number(b === mine) - Number(a === mine),
  )
  const ids = idsByName(champions)
  const [ours, theirs] = order
  const lead =
    ours !== undefined && theirs !== undefined ? ours[1].itemGold - theirs[1].itemGold : null
  return (
    <>
      <Board
        title={`${live.mode ? modeName(live.mode) : 'Live game'} · ${duration(Math.floor(live.gameTime))}`}
        span={12}
        aside={at === null ? undefined : <Ago at={at} />}
      >
        <Measures
          items={[
            ...order.map(([team, t]) => ({
              k: team === mine ? 'Your team' : 'Enemy team',
              v: `${String(t.kills)} kills · ${compact(t.itemGold)} in items`,
            })),
            ...(lead === null
              ? []
              : [
                  {
                    k: 'Item lead',
                    v: `${lead >= 0 ? '+' : ''}${compact(lead)}`,
                    tone: lead >= 0 ? ('ok' as const) : ('warn' as const),
                  },
                ]),
            { k: 'Your gold', v: num(live.me.gold) },
          ]}
        />
        {order.map(([team, t]) => (
          <TeamTable
            key={team}
            t={t}
            mine={team === mine}
            me={live.me.riotId}
            ids={ids}
            patch={patch}
          />
        ))}
        <p className={CAPTION}>
          Item value is what each player&apos;s items cost: the closest the game comes to showing
          the other team&apos;s gold. Nothing here is hidden from you in the game itself.
        </p>
      </Board>
      <MyStatsBoard live={live} />
      <EventsBoard live={live} />
    </>
  )
}

function TeamTable({
  t,
  mine,
  me,
  ids,
  patch,
}: {
  t: LiveTeam
  mine: boolean
  me: string | null
  ids: Map<string, number>
  patch: string | null
}) {
  return (
    <table className={TABLE}>
      <thead>
        <tr className={TABLE_HEAD}>
          <th className="text-left">{mine ? 'Your team' : 'Enemy team'}</th>
          <th className={NUM_CELL}>K / D / A</th>
          <th className={NUM_CELL}>CS</th>
          <th className="pl-5 text-left">Items</th>
          <th className={NUM_CELL}>Value</th>
        </tr>
      </thead>
      <tbody>
        {t.players.map((p) => (
          <tr key={p.riotId} className={TABLE_ROW_DENSE}>
            <td>
              <PlayerCell p={p} id={ids.get(p.champion) ?? null} me={p.riotId === me} />
            </td>
            <td className={NUM_CELL}>
              <KdaCell k={p.kills} d={p.deaths} a={p.assists} />
            </td>
            <td className={NUM_CELL}>{p.cs}</td>
            <td className="pl-5">
              <Items ids={slots(p)} patch={patch} />
            </td>
            <td className={NUM_CELL}>{compact(p.itemGold)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  )
}

function PlayerCell({ p, id, me }: { p: LivePlayer; id: number | null; me: boolean }) {
  return (
    <span className="flex items-center gap-2.5">
      <span className="relative">
        <ChampIcon id={id} name={p.champion} size={32} dim={p.isDead} />
        {p.level !== null && (
          <span className="absolute -right-1 -bottom-1 rounded-full bg-background px-1 text-[0.62rem] tabular-nums ring-1 ring-hairline">
            {p.level}
          </span>
        )}
      </span>
      <span className="min-w-0">
        <span className={`${CELL_NAME} flex items-center gap-1.5`}>
          {p.champion}
          {me && <Chip tone="accent">you</Chip>}
          {p.isDead && <Chip tone="bad">{num(Math.ceil(p.respawn ?? 0))}s</Chip>}
        </span>
        <span className={CELL_SUB}>
          {p.riotId}
          {p.position && p.position !== 'NONE' && ` · ${title(p.position)}`}
          {p.spells.length > 0 && ` · ${p.spells.join(' + ')}`}
        </span>
      </span>
    </span>
  )
}

/** The active player's champion stats, as the game reports them. */
function MyStatsBoard({ live }: { live: LiveSummary }) {
  const st = live.me.stats as Record<string, unknown>
  const v = (k: string) => (typeof st[k] === 'number' ? (st[k] as number) : null)
  const pair = (a: string, b: string) => (v(a) === null ? null : `${num(v(a))} / ${num(v(b))}`)
  const items = [
    { k: 'Health', v: pair('currentHealth', 'maxHealth') },
    { k: 'Mana or energy', v: v('resourceMax') ? pair('resourceValue', 'resourceMax') : null },
    { k: 'Attack damage', v: v('attackDamage') === null ? null : num(v('attackDamage')) },
    { k: 'Ability power', v: v('abilityPower') === null ? null : num(v('abilityPower')) },
    { k: 'Armor', v: v('armor') === null ? null : num(v('armor')) },
    { k: 'Magic resist', v: v('magicResist') === null ? null : num(v('magicResist')) },
    { k: 'Attack speed', v: v('attackSpeed') === null ? null : num(v('attackSpeed'), 2) },
    { k: 'Move speed', v: v('moveSpeed') === null ? null : num(v('moveSpeed')) },
    { k: 'Ability haste', v: v('abilityHaste') === null ? null : num(v('abilityHaste')) },
    {
      k: 'Crit chance',
      v: v('critChance') === null ? null : `${num((v('critChance') ?? 0) * 100)}%`,
    },
  ].filter((x): x is { k: string; v: string } => x.v !== null)
  return (
    <Board title="Your champion" span={6} aside={`level ${num(live.me.level)}`}>
      {items.length === 0 ? (
        <p className={CAPTION}>The game reports no stats while spectating.</p>
      ) : (
        <Measures items={items} />
      )}
    </Board>
  )
}

const EVENT: Record<string, string> = {
  GameStart: 'Game started',
  MinionsSpawning: 'Minions spawn',
  FirstBlood: 'First blood',
  FirstBrick: 'First tower',
  ChampionKill: 'Kill',
  Multikill: 'Multikill',
  Ace: 'Ace',
  TurretKilled: 'Tower destroyed',
  InhibKilled: 'Inhibitor destroyed',
  InhibRespawned: 'Inhibitor back',
  DragonKill: 'Dragon',
  HeraldKill: 'Rift Herald',
  BaronKill: 'Baron',
  HordeKill: 'Voidgrub',
  GameEnd: 'Game over',
}

function EventsBoard({ live }: { live: LiveSummary }) {
  const events = [...live.events].reverse().slice(0, 12)
  return (
    <Board
      title="What happened"
      span={6}
      aside={
        live.events.length > 12
          ? `newest 12 of ${String(live.events.length)}`
          : `${String(live.events.length)} events`
      }
    >
      {events.length === 0 ? (
        <p className={CAPTION}>Nothing yet.</p>
      ) : (
        <table className={TABLE}>
          <tbody>
            {events.map((e) => (
              <tr key={e.id} className={TABLE_ROW_DENSE}>
                <td className={`${MONO} w-14 text-muted-foreground tabular-nums`}>
                  {duration(Math.floor(e.time))}
                </td>
                <td>
                  <span className={CELL_NAME}>{EVENT[e.name] ?? e.name}</span>
                  <span className={`${CELL_SUB} ml-2`}>{eventDetail(e.detail)}</span>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </Board>
  )
}

/** The event's own fields, the people in it first. */
function eventDetail(d: Record<string, unknown>): string {
  const parts: string[] = []
  if (typeof d.KillerName === 'string') parts.push(d.KillerName)
  if (typeof d.VictimName === 'string') parts.push(`→ ${d.VictimName}`)
  if (Array.isArray(d.Assisters) && d.Assisters.length > 0)
    parts.push(`with ${d.Assisters.join(', ')}`)
  if (typeof d.DragonType === 'string') parts.push(d.DragonType)
  if (typeof d.KillStreak === 'number') parts.push(`×${String(d.KillStreak)}`)
  if (d.Stolen === 'True' || d.Stolen === true) parts.push('stolen')
  return parts.join(' ')
}

/** Six item slots and the trinket, in their slots. */
function slots(p: LivePlayer): number[] {
  const out = [0, 0, 0, 0, 0, 0, 0]
  for (const i of p.items) if (i.slot >= 0 && i.slot < 7) out[i.slot] = i.id
  return out
}

function idsByName(champions: Record<number, string>): Map<string, number> {
  // The lowest id for a name: special modes add copies.
  const ids = new Map<string, number>()
  for (const [id, name] of Object.entries(champions)) if (!ids.has(name)) ids.set(name, Number(id))
  return ids
}

const MODES: Record<string, string> = {
  CLASSIC: "Summoner's Rift",
  ARAM: 'ARAM',
  URF: 'URF',
  CHERRY: 'Arena',
  SWIFTPLAY: 'Swiftplay',
  PRACTICETOOL: 'Practice Tool',
}

export function modeName(mode: string | null | undefined): string {
  if (typeof mode !== 'string' || mode === '') return '—'
  return MODES[mode] ?? title(mode)
}

function title(w: string | null | undefined): string {
  if (typeof w !== 'string') return ''
  return w.charAt(0).toUpperCase() + w.slice(1).toLowerCase()
}
