import { CELL_NAME, CELL_SUB } from '@daedalus/ui/components/table'
import { FOOT, INPUT_FORM, NOTE } from '@daedalus/ui/components/tokens'
import { Button } from '@daedalus/ui/components/ui/button'
import { Input } from '@daedalus/ui/components/ui/input'
import { useAction } from '@daedalus/ui/components/use-action'
import { Board } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { type FormEvent, useState } from 'react'
import { type Analysis, clockText, type Unnamed } from './analysis'
import type { AoeGame } from './read'
import { teachAoeNameFn } from './server'

// The ids in this game that no dataset names yet ("tech 906"), each with
// where it first shows up, so the player can tell what it was and say so.
// A name saved here (or with the aoe.name tool) applies to every game, old
// ones included (../controller/keep.rs).

/** Where a label first appears in the game, said in a few words. */
function firstSeen(a: Analysis, label: string): string | null {
  const seen: { t: number; text: string }[] = []
  for (const p of a.players) {
    const r = p.researched.find((x) => x.name === label)
    if (r !== undefined) seen.push({ t: r.t, text: `${p.name} researched it` })
    const q = p.queued.find((x) => x.name === label)
    if (q !== undefined) seen.push({ t: q.first, text: `${p.name} queued it` })
    if (p.civ === label) seen.push({ t: 0, text: `${p.name} plays it` })
  }
  const s = a.sites.find((x) => x.name === label)
  const who = a.players.find((p) => p.number === s?.p)
  if (s !== undefined) seen.push({ t: s.t, text: `${who?.name ?? 'someone'} placed it` })
  const first = seen.sort((x, y) => x.t - y.t)[0]
  if (first === undefined) return null
  return first.t === 0 ? first.text : `${first.text} at ${clockText(first.t)}`
}

export function UnnamedBoard({ game }: { game: AoeGame }) {
  const a = game.analysis
  if (a.unnamed.length === 0) return null
  return (
    <Board title="Unnamed" span={6} aside="Not known by name yet">
      <ul className="m-0 flex list-none flex-col gap-3 p-0">
        {a.unnamed.map((u) => (
          <NameRow key={u.label} u={u} seen={firstSeen(a, u.label)} />
        ))}
      </ul>
      <p className={FOOT}>
        The game's names come from community datasets, which lag the game. Say what one of these is
        and it is shown by that name from now on, in this game and every other. The assistant asks
        the same during a game and saves the answer here.
      </p>
    </Board>
  )
}

function NameRow({ u, seen }: { u: Unnamed; seen: string | null }) {
  const [name, setName] = useState('')
  const { run, busy, error } = useAction()

  function submit(e: FormEvent) {
    e.preventDefault()
    if (name.trim() === '' || busy) return
    run(() => teachAoeNameFn({ data: { kind: u.kind, id: u.id, name } }), {
      onDone: () => setName(''),
    })
  }

  return (
    <li>
      <form onSubmit={submit} className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <span className="min-w-[10rem] flex-1">
          <span className={cn(CELL_NAME, 'block font-mono')}>{u.label}</span>
          {seen !== null && <span className={CELL_SUB}>{seen}</span>}
        </span>
        <Input
          className={cn(INPUT_FORM, 'w-[14rem] max-w-full')}
          value={name}
          maxLength={80}
          placeholder="What it is"
          aria-label={`What ${u.label} is`}
          onChange={(e) => setName(e.target.value)}
        />
        <Button type="submit" size="sm" disabled={busy || name.trim() === ''}>
          {busy ? 'Saving' : 'Save'}
        </Button>
      </form>
      {error !== null && <p className={cn(NOTE, 'm-0 text-danger-ink')}>{error}</p>}
    </li>
  )
}
