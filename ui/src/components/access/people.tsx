import { PlusIcon } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import { type Person, people, post, type Role, type Session } from '../../lib/browser-sign-in'
import { cn } from '../../lib/cn'
import { DAY, LocalTime } from '../ago'
import { Letter, SettingRow, TextField } from '../settings/parts'
import { ERROR_NOTE, NOTE_SHOWN } from '../settings/shared'
import { AskDialog, DialogFoot, PanelFacts, PanelPart, SidePanel } from '../settings/side-panel'
import { Bar } from '../skeleton'
import { CELL_NAME, CELL_QUIET, TABLE, TABLE_HEAD, TABLE_ROW } from '../table'
import { Button } from '../ui/button'
import { Picker } from '../ui/picker'
import { Switch } from '../ui/switch'
import { useAction } from '../use-action'
import { PASSWORD_HINT } from './own-password'

// Settings › People: everyone who may open Daedalus, for its owner. The controller refuses what an
// owner may not do (the last owner stays one); this only draws it.

const ROLES: { value: Role; label: string; may: string }[] = [
  { value: 'owner', label: 'Owner', may: 'Everything' },
  {
    value: 'member',
    label: 'Member',
    may: 'Their own name, mail and password. Nothing of the server',
  },
  { value: 'guest', label: 'Guest', may: 'Sign in, and nothing more yet' },
]
const roleOf = (r: Role) => ROLES.find((x) => x.value === r) as (typeof ROLES)[number]

const devices = (n: number) => (n === 0 ? 'Nowhere' : n === 1 ? 'One browser' : `${n} browsers`)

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
    people()
      .then((v) => setList(Array.isArray(v) ? v : v.reason))
      .catch(() => setList('The server did not answer.'))
  }, [])
  useEffect(load, [load])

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

function PersonPanel({
  person: p,
  self,
  onClose,
  onStep,
  onChanged,
}: {
  person: Person
  self: boolean
  onClose: () => void
  onStep: ((by: 1 | -1) => void) | undefined
  onChanged: () => void
}) {
  const { run, busy, error, notice } = useAction()
  const [linking, setLinking] = useState(false)
  const act = (path: string, body: Record<string, string>, said: string) =>
    run(() => post(path, { username: p.username, ...body }), {
      invalidate: false,
      notice: said,
      onDone: onChanged,
    })
  return (
    <SidePanel
      over="Person"
      face={<Letter name={p.username} size={48} />}
      title={p.username}
      detail={p.disabled ? 'May not sign in' : roleOf(p.role).label}
      onClose={onClose}
      onStep={onStep}
      foot={
        <>
          {p.pocketId === null ? (
            <Button variant="outline" disabled={busy} onClick={() => setLinking(true)}>
              Link to Pocket ID
            </Button>
          ) : (
            <Button
              variant="outline"
              disabled={busy}
              onClick={() =>
                act('people/pocket-id/unlink', {}, 'Not linked to Pocket ID any more.')
              }
            >
              Unlink
            </Button>
          )}
          <Button
            variant="destructive"
            disabled={busy || p.sessions === 0}
            onClick={() => act('people/revoke', {}, `${p.username} is signed out everywhere.`)}
          >
            Sign out everywhere
          </Button>
        </>
      }
    >
      <PanelPart>
        <PanelFacts
          rows={[
            { k: 'Signed in on', v: devices(p.sessions) },
            {
              k: 'Pocket ID account',
              v:
                p.pocketId === null ? (
                  'Not linked'
                ) : (
                  <>
                    Linked by {p.pocketId.linkedBy},{' '}
                    <LocalTime at={p.pocketId.linkedAt * 1000} opts={DAY} />
                  </>
                ),
            },
            ...(p.pocketId === null
              ? []
              : [
                  {
                    k: 'Its number there',
                    v: <span className="font-mono text-note">{p.pocketId.subject}</span>,
                  },
                ]),
          ]}
        />
      </PanelPart>
      <PanelPart title="What they may do">
        <SettingRow name="Role" note={roleOf(p.role).may}>
          <Picker
            value={p.role}
            options={ROLES.map(({ value, label }) => ({ value, label }))}
            aria-label={`Role of ${p.username}`}
            busy={busy}
            failed={error !== null}
            className="w-[8rem]"
            onChange={(role) =>
              act('people/role', { role }, `Now ${roleOf(role as Role).label.toLowerCase()}.`)
            }
          />
        </SettingRow>
        <SettingRow
          name="May sign in"
          note={self ? 'This is you: turning it off signs you out' : 'Off signs them out at once'}
        >
          <Switch
            aria-label={`${p.username} may sign in`}
            checked={!p.disabled}
            disabled={busy}
            onCheckedChange={(on) =>
              act(
                on ? 'people/enable' : 'people/disable',
                {},
                on ? 'May sign in again.' : 'Signed out, and may not sign in.',
              )
            }
          />
        </SettingRow>
      </PanelPart>
      <div aria-live="polite" className="mt-3">
        {error !== null && <p className={ERROR_NOTE}>{error}</p>}
        {notice !== null && <p className={NOTE_SHOWN}>{notice}</p>}
      </div>
      {linking && (
        <LinkPerson
          person={p}
          onClose={() => setLinking(false)}
          onDone={() => {
            setLinking(false)
            onChanged()
          }}
        />
      )}
    </SidePanel>
  )
}

/**
 * The one thing of Pocket ID a person may carry: the account Settings › You edits for them, linked by
 * its number and never matched by a name or a mail.
 */
function LinkPerson({
  person,
  onClose,
  onDone,
}: {
  person: Person
  onClose: () => void
  onDone: () => void
}) {
  const [subject, setSubject] = useState('')
  const { run, busy, error } = useAction()
  return (
    <AskDialog
      title={`Link ${person.username} to Pocket ID`}
      detail="Then their name, mail and picture there are the ones on their page here."
      onClose={onClose}
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault()
          run(() => post('people/pocket-id', { username: person.username, subject }), {
            invalidate: false,
            onDone,
          })
        }}
      >
        <TextField
          label="Number of the account"
          autoComplete="off"
          className="font-mono"
          hint="In Pocket ID, open the person: it is the last part of the address."
          value={subject}
          onValue={setSubject}
        />
        {error !== null && (
          <p role="alert" className={ERROR_NOTE}>
            {error}
          </p>
        )}
        <DialogFoot>
          <Button type="button" variant="outline" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" disabled={busy || subject.trim() === ''}>
            Link
          </Button>
        </DialogFoot>
      </form>
    </AskDialog>
  )
}

function AddPerson({ onClose, onDone }: { onClose: () => void; onDone: () => void }) {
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
            onDone: () => {
              onDone()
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
          <Button type="button" variant="outline" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" disabled={busy || username === '' || password === ''}>
            Add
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
