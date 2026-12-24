import { type FormEvent, useState } from 'react'
import { DAY, LocalTime } from '../../../components/ago'
import { SECTION_SPAN } from '../../../components/modules/parts'
import { CELL_NAME, CELL_QUIET, TABLE, TABLE_HEAD, TABLE_ROW } from '../../../components/table'
import { TableSection } from '../../../components/table-section'
import { EMPTY, FOOT, MONO, NOTE } from '../../../components/tokens'
import { Button } from '../../../components/ui/button'
import { Input } from '../../../components/ui/input'
import { Switch } from '../../../components/ui/switch'
import { useAction } from '../../../components/use-action'
import { Chip } from '../../../components/viz'
import { cn } from '../../../lib/cn'
import { DASH } from '../../../lib/format'
import { useShown } from '../../../lib/shown'
import { addPlayerFn, removePlayerFn, setPlayerOpFn } from '../../../server/players'
import type { GamingData } from '../data'

// Who may join the Minecraft server, edited in place.
//
// Every control is a site edit (site.json `modules.players.minecraft`) and
// lands on the next Apply, like the service cog's
// (components/service-settings.tsx): it writes the draft, says what the
// draft would do, and rebuilds nothing. A name is resolved against Mojang
// before it is written, so what goes in is an account, never a guess.

type Row = Extract<GamingData, { tab: 'minecraft' }>['roster'][number]

/* The roster: the player, when they last joined, their skin, op, and the one action.
   Last joined and the skin step away first; op and the action never do. */
const GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1.6fr)_8rem_7rem_3rem_6rem]',
  '@max-[44rem]/table:grid-cols-[minmax(0,1fr)_2.5rem_5.5rem] @max-[44rem]/table:gap-x-3',
)
const HIDE_NARROW = '@max-[44rem]/table:hidden'
const HEAD = 'size-8 flex-none rounded-md [image-rendering:pixelated]'
const HEAD_BLANK = cn(
  HEAD,
  'grid place-items-center bg-lifted text-ui font-semibold text-muted-foreground',
)
const INPUT = 'w-[13rem] min-w-0 max-rail:flex-1'

export function RosterBoard({
  rows,
  historyUnavailable = false,
}: {
  rows: Row[]
  historyUnavailable?: boolean
}) {
  const allowed = rows.filter((r) => r.state !== 'removing').length
  return (
    <TableSection
      title="Who gets in"
      className={SECTION_SPAN[12]}
      aside={allowed === 0 ? 'Nobody yet' : `${String(allowed)} may join`}
    >
      {rows.length === 0 ? (
        <p className={EMPTY}>Nobody is on the list, so the server turns everyone away.</p>
      ) : (
        <ul className={TABLE}>
          <li className={cn(GRID, TABLE_HEAD)}>
            <span>Player</span>
            <span className={HIDE_NARROW}>Last joined</span>
            <span className={HIDE_NARROW}>Skin</span>
            <span>Op</span>
            <span />
          </li>
          {rows.map((r) => (
            <PlayerRow key={r.uuid} r={r} historyUnavailable={historyUnavailable} />
          ))}
        </ul>
      )}
      <AddPlayer />
      <p className={FOOT}>
        Kept in site.json (<span className={MONO}>modules.players.minecraft</span>) and changed when
        you apply. The game goes on: only the people taken off are sent away. Every name is checked
        with Mojang before it goes on the list, and the server knows players by their account, so
        one who takes another name still gets in.
      </p>
    </TableSection>
  )
}

function PlayerRow({ r, historyUnavailable }: { r: Row; historyUnavailable: boolean }) {
  const missing = historyUnavailable ? 'Not known' : 'Not in 30 days'
  const { run, busy, error } = useAction()
  const [op, showOp] = useShown(r.op, busy, error !== null)

  const removing = r.state === 'removing'
  const skin = [r.model === 'slim' ? 'Slim arms' : r.model === 'classic' ? 'Classic arms' : null]
    .concat(r.cape ? ['cape'] : [])
    .filter(Boolean)
    .join(', ')
  return (
    <li className={cn(GRID, TABLE_ROW, 'py-2.5', removing && 'opacity-60')}>
      <div className="flex min-w-0 items-center gap-3">
        {r.head === null ? (
          <span className={HEAD_BLANK} aria-hidden>
            {r.name.slice(0, 1).toUpperCase()}
          </span>
        ) : (
          <img className={HEAD} src={r.head} alt="" width={32} height={32} />
        )}
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2">
            <span className={cn(CELL_NAME, removing && 'line-through')}>{r.name}</span>
            {r.state === 'adding' && <Chip tone="info">Joins after Apply</Chip>}
            {removing && <Chip tone="warn">Leaves after Apply</Chip>}
            {r.opPending && !removing && (
              <Chip tone="info">
                {r.op ? 'Runs it after Apply' : 'No longer runs it after Apply'}
              </Chip>
            )}
          </div>
          <p className="m-0 flex min-w-0 gap-x-2.5 text-note text-muted-foreground">
            <span className="truncate font-mono text-axis leading-5" title={r.uuid}>
              {r.uuid}
            </span>
            {r.renamed !== null && <span className="flex-none">Now {r.renamed} on Mojang</span>}
          </p>
          {/* The columns that step away on a phone, said here so nothing is lost. */}
          <p className="m-0 hidden text-note text-muted-foreground @max-[44rem]/table:block">
            {r.lastSeen === null ? (
              missing
            ) : (
              <>
                Last joined <LocalTime at={r.lastSeen} opts={DAY} />
              </>
            )}
            {skin === '' ? '' : `, ${skin.toLowerCase()}`}
          </p>
          {error !== null && (
            <p role="alert" className={cn(NOTE, 'm-0 text-danger-ink')}>
              {error}
            </p>
          )}
        </div>
      </div>

      <span className={cn(CELL_QUIET, HIDE_NARROW)}>
        {r.lastSeen === null ? missing : <LocalTime at={r.lastSeen} opts={DAY} />}
      </span>
      <span className={cn(CELL_QUIET, 'truncate', HIDE_NARROW)}>{skin === '' ? DASH : skin}</span>

      <span className="flex items-center">
        {!removing && (
          <Switch
            aria-label={`${r.name} may run commands`}
            checked={op}
            disabled={busy}
            onCheckedChange={(v) => {
              showOp(v)
              run(() => setPlayerOpFn({ data: { id: 'minecraft', uuid: r.uuid, op: v } }))
            }}
          />
        )}
      </span>

      <span className="flex justify-end">
        {removing ? (
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() =>
              run(() =>
                addPlayerFn({ data: { id: 'minecraft', name: r.renamed ?? r.name, op: r.op } }),
              )
            }
          >
            {busy ? 'Keeping…' : 'Keep'}
          </Button>
        ) : (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={busy}
            onClick={() => run(() => removePlayerFn({ data: { id: 'minecraft', uuid: r.uuid } }))}
          >
            {busy ? 'Removing…' : 'Remove'}
          </Button>
        )}
      </span>
    </li>
  )
}

function AddPlayer() {
  const [name, setName] = useState('')
  const [op, setOp] = useState(false)
  const { run, busy, error, notice } = useAction()

  function submit(e: FormEvent) {
    e.preventDefault()
    if (name.trim() === '' || busy) return
    const typed = name.trim()
    run(() => addPlayerFn({ data: { id: 'minecraft', name, op } }), {
      notice: (out) => {
        const got = out.player?.name ?? typed
        return got === typed
          ? `${got} is on the list, and gets in after Apply.`
          : `Mojang calls this one ${got}, who gets in after Apply.`
      },
      onDone: () => {
        setName('')
        setOp(false)
      },
    })
  }

  return (
    <form onSubmit={submit} className="flex items-center gap-2.5 max-rail:flex-wrap">
      <Input
        className={INPUT}
        value={name}
        placeholder="Java username"
        aria-label="Java username to add"
        maxLength={16}
        readOnly={busy}
        spellCheck={false}
        autoCapitalize="off"
        autoComplete="off"
        onChange={(e) => setName(e.target.value)}
      />
      <span className={cn(NOTE, 'flex items-center gap-1.5')}>
        Op
        <Switch aria-label="Add as op" checked={op} disabled={busy} onCheckedChange={setOp} />
      </span>
      <Button type="submit" size="sm" variant="outline" disabled={busy || name.trim() === ''}>
        {busy ? 'Checking with Mojang…' : 'Add'}
      </Button>
      {(error ?? notice) !== null && (
        <span
          role={error !== null ? 'alert' : 'status'}
          className={cn(NOTE, error !== null && 'text-danger-ink')}
        >
          {error ?? notice}
        </span>
      )}
    </form>
  )
}
