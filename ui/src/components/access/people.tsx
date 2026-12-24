import { PlusIcon } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import { type Person, people, post, type Role, type Session } from '../../lib/browser-sign-in'
import { cn } from '../../lib/cn'
import { Letter, TextField } from '../settings/parts'
import { ERROR_NOTE } from '../settings/shared'
import { AskDialog, DialogCancel, DialogFoot } from '../settings/side-panel'
import { Bar } from '../skeleton'
import { CELL_NAME, CELL_QUIET, TABLE, TABLE_HEAD, TABLE_ROW } from '../table'
import { Button } from '../ui/button'
import { Picker } from '../ui/picker'
import { useAction } from '../use-action'
import { PASSWORD_HINT } from './own-password'
import { devices, PersonPanel, ROLES, roleOf } from './person'

// Settings › People: everyone who may open Daedalus, for its owner. The controller refuses what an
// owner may not do (the last owner stays one); this only draws it.

const GRID = cn(
  'grid items-center gap-x-5 grid-cols-[minmax(0,1.3fr)_minmax(0,1fr)_minmax(0,1fr)_8rem]',
  '@max-[40rem]/table:grid-cols-[minmax(0,1fr)_auto]',
)
const WIDE = '@max-[40rem]/table:hidden'

export function People({
  me,
  adding,
  onAdding,
}: {
  me: Extract<Session, { state: 'signed-in' }>
  adding: boolean
  onAdding: (open: boolean) => void
}) {
  const [list, setList] = useState<Person[] | string>()
  const [open, setOpen] = useState<string | null>(null)

  const load = useCallback(() => {
    // A list that was read stays when it cannot be read again.
    const not = (why: string) => setList((was) => (Array.isArray(was) ? was : why))
    return people()
      .then((v) => (Array.isArray(v) ? setList(v) : not(v.reason)))
      .catch(() => not('The server did not answer.'))
  }, [])
  useEffect(() => void load(), [load])

  if (typeof list === 'string') return <p className={ERROR_NOTE}>{list}</p>
  const at = list?.findIndex((p) => p.username === open) ?? -1
  const person = list?.[at]
  return (
    <>
      <ul className={TABLE} data-place="settings/people#People">
        <li className={cn(GRID, TABLE_HEAD)}>
          <span>Name</span>
          <span>May</span>
          <span className={WIDE}>Pocket ID</span>
          <span className={cn(WIDE, 'text-right')}>Signed in on</span>
        </li>
        {list === undefined ? (
          <li className={cn(GRID, TABLE_ROW)}>
            <Bar w="60%" />
            <Bar w="40%" />
          </li>
        ) : (
          list.map((p) => (
            <li
              key={p.username}
              className={cn(
                GRID,
                TABLE_ROW,
                'before:-z-10 before:-inset-x-3 before:-inset-y-px before:absolute before:rounded-lg hover:before:bg-raised',
                open === p.username && 'before:bg-selected hover:before:bg-selected',
              )}
            >
              <span className="flex min-w-0 items-center gap-3">
                <Letter name={p.username} size={28} />
                <button
                  type="button"
                  aria-expanded={open === p.username}
                  className={cn(
                    CELL_NAME,
                    'cursor-pointer border-0 bg-transparent p-0 text-left after:absolute after:inset-0',
                  )}
                  onClick={() => setOpen(open === p.username ? null : p.username)}
                >
                  {p.username}
                </button>
                {p.username === me.username && <span className={CELL_QUIET}>You</span>}
              </span>
              <span className={CELL_QUIET}>
                {p.disabled ? 'May not sign in' : roleOf(p.role).label}
              </span>
              <span className={cn(CELL_QUIET, WIDE)}>
                {p.pocketId === null ? 'Not linked' : 'Linked'}
              </span>
              <span className={cn(CELL_QUIET, WIDE, 'text-right')}>{devices(p.sessions)}</span>
            </li>
          ))
        )}
      </ul>
      {person !== undefined && list !== undefined && (
        <PersonPanel
          key={person.username}
          person={person}
          self={person.username === me.username}
          onClose={() => setOpen(null)}
          onStep={
            list.length < 2
              ? undefined
              : (by) => setOpen(list[(at + by + list.length) % list.length]?.username ?? null)
          }
          onChanged={load}
        />
      )}
      {adding && <AddPerson onClose={() => onAdding(false)} onDone={load} />}
    </>
  )
}

function AddPerson({ onClose, onDone }: { onClose: () => void; onDone: () => Promise<void> }) {
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [role, setRole] = useState<Role>('member')
  const { run, busy, error } = useAction()
  return (
    <AskDialog title="Add someone" onClose={onClose}>
      <form
        className="flex flex-col gap-4"
        data-place="settings/people#Add a person"
        onSubmit={(e) => {
          e.preventDefault()
          run(() => post('people/add', { username, password, role }), {
            invalidate: false,
            onDone: async () => {
              await onDone()
              onClose()
            },
          })
        }}
      >
        <TextField
          label="User name"
          autoComplete="off"
          autoCapitalize="none"
          value={username}
          onValue={setUsername}
        />
        <TextField
          label="First password"
          type="password"
          autoComplete="new-password"
          hint={`${PASSWORD_HINT}. They change it on their own page.`}
          value={password}
          onValue={setPassword}
        />
        <div className="flex flex-col gap-1.5">
          <span className="text-ui font-semibold">May</span>
          <Picker
            value={role}
            options={ROLES.map(({ value, label }) => ({ value, label }))}
            aria-label="Role"
            onChange={(v) => setRole(v as Role)}
          />
          <span className="text-note text-muted-foreground">{roleOf(role).may}</span>
        </div>
        {error !== null && (
          <p role="alert" className={ERROR_NOTE}>
            {error}
          </p>
        )}
        <DialogFoot>
          <DialogCancel />
          <Button type="submit" disabled={busy || username === '' || password === ''}>
            {busy ? 'Adding' : 'Add'}
          </Button>
        </DialogFoot>
      </form>
    </AskDialog>
  )
}

export const AddButton = ({ onClick }: { onClick: () => void }) => (
  <Button variant="outline" onClick={onClick}>
    <PlusIcon />
    Add someone
  </Button>
)
