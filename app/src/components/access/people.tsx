import { useCallback, useEffect, useId, useState } from 'react'
import { type Person, people, post, ROLES, type Role } from '../../lib/browser-sign-in'
import { ERROR_NOTE, FIELD_LABEL, Mono, NOTE_SHOWN } from '../settings/shared'
import { LIST, ROW, ROW_MAIN, ROW_SIDE } from '../tokens'
import { Button } from '../ui/button'
import { Input } from '../ui/input'
import { Picker } from '../ui/picker'
import { useAction } from '../use-action'
import { FIELD } from './frame'

// An owner's list of people on the controller's own sign-in (wave 6.4.2):
// each one's role, changed at once for their open sessions too, their open
// sessions ended, their sign-in switched off or on, and a new person added. The controller refuses anything
// an owner may not do (the last owner stays one); this only draws it.

const ROLE_OPTIONS = ROLES.map((r) => ({ value: r, label: r }))

const SECTION_TITLE = 'm-0 text-[0.875rem] [font-weight:560]'

export function People({ onChanged }: { onChanged: () => void }) {
  const [list, setList] = useState<Person[] | string>()
  const { run, busy, error, notice } = useAction()

  const load = useCallback(() => {
    people()
      .then((v) => setList(Array.isArray(v) ? v : v.reason))
      .catch(() => setList('The controller did not answer.'))
  }, [])
  useEffect(load, [load])

  const act = (path: string, body: Record<string, string>, said: string) =>
    run(() => post(path, body), {
      invalidate: false,
      notice: said,
      onDone: () => {
        load()
        onChanged()
      },
    })

  return (
    <section className="flex flex-col gap-3 border-hairline border-t pt-5">
      <h2 className={SECTION_TITLE}>People</h2>
      {list === undefined ? (
        <p className={NOTE_SHOWN}>Reading…</p>
      ) : typeof list === 'string' ? (
        <p className={ERROR_NOTE}>{list}</p>
      ) : (
        <div className={LIST}>
          {list.map((p) => (
            <div key={p.username} className={`${ROW} flex-wrap`}>
              <span className={ROW_MAIN}>
                <Mono>{p.username}</Mono>
                {p.disabled && ' (disabled)'}
              </span>
              <span className={ROW_SIDE}>
                {p.sessions === 1 ? '1 session' : `${p.sessions} sessions`}
              </span>
              <Picker
                value={p.role}
                options={ROLE_OPTIONS}
                disabled={busy}
                className="w-[7.5rem]"
                onChange={(role) =>
                  act(
                    'people/role',
                    { username: p.username, role },
                    `${p.username} is now ${role}.`,
                  )
                }
              />
              <Button
                variant="outline"
                size="sm"
                disabled={busy || p.sessions === 0}
                onClick={() =>
                  act(
                    'people/revoke',
                    { username: p.username },
                    `Ended the sessions of ${p.username}.`,
                  )
                }
              >
                End sessions
              </Button>
              <Button
                variant="outline"
                size="sm"
                disabled={busy}
                onClick={() =>
                  act(
                    p.disabled ? 'people/enable' : 'people/disable',
                    { username: p.username },
                    p.disabled
                      ? `${p.username} can sign in again.`
                      : `${p.username} is signed out and can no longer sign in.`,
                  )
                }
              >
                {p.disabled ? 'Enable' : 'Disable'}
              </Button>
              <PocketIdLinkRow person={p} busy={busy} act={act} />
            </div>
          ))}
        </div>
      )}
      {error !== null && <p className={ERROR_NOTE}>{error}</p>}
      {notice !== null && <p className={NOTE_SHOWN}>{notice}</p>}
      <AddPerson busy={busy} add={act} />
    </section>
  )
}

// Wraps in full: ROW_SIDE stops at 60% of its row and cuts the rest off.
const LINK_NOTE = 'min-w-0 flex-auto break-words text-[0.72rem] text-muted-foreground'

// The one dependency a person may carry on Pocket ID: the account Settings ›
// Profile edits for them, linked by its id (never matched by a name or an
// email). Without one they use everything else, and Profile says so.
function PocketIdLinkRow({
  person,
  busy,
  act,
}: {
  person: Person
  busy: boolean
  act: (path: string, body: Record<string, string>, said: string) => void
}) {
  const id = useId()
  const [subject, setSubject] = useState('')
  const link = person.pocketId
  if (link !== null) {
    return (
      <span className="flex min-w-0 basis-full items-center gap-2">
        <span className={LINK_NOTE}>
          Pocket ID account <Mono>{link.subject}</Mono>, linked by {link.linkedBy}
        </span>
        <Button
          variant="outline"
          size="sm"
          disabled={busy}
          onClick={() =>
            act(
              'people/pocket-id/unlink',
              { username: person.username },
              `${person.username} has no Pocket ID account linked now.`,
            )
          }
        >
          Unlink
        </Button>
      </span>
    )
  }
  return (
    <form
      className="flex min-w-0 basis-full flex-col gap-1.5"
      onSubmit={(e) => {
        e.preventDefault()
        act(
          'people/pocket-id',
          { username: person.username, subject },
          `Linked ${person.username} to that Pocket ID account.`,
        )
        setSubject('')
      }}
    >
      <label className={LINK_NOTE} htmlFor={id}>
        No Pocket ID account linked. Its id, from Pocket ID's Users page:
      </label>
      <span className="flex items-center gap-2">
        <Input
          id={id}
          value={subject}
          autoComplete="off"
          className="min-w-0 flex-1"
          onChange={(e) => setSubject(e.target.value)}
        />
        <Button type="submit" variant="outline" size="sm" disabled={busy || subject.trim() === ''}>
          Link
        </Button>
      </span>
    </form>
  )
}

function AddPerson({
  busy,
  add,
}: {
  busy: boolean
  add: (path: string, body: Record<string, string>, said: string) => void
}) {
  const ids = { user: useId(), pass: useId(), role: useId() }
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [role, setRole] = useState<Role>('member')

  return (
    <form
      className="flex flex-col gap-3 pt-2"
      onSubmit={(e) => {
        e.preventDefault()
        add('people/add', { username, password, role }, `Added ${username} as ${role}.`)
        setPassword('')
      }}
    >
      <h3 className={SECTION_TITLE}>Add a person</h3>
      <div className="grid gap-3 sm:grid-cols-[1fr_1fr_8rem]">
        <div className={FIELD}>
          <label className={FIELD_LABEL} htmlFor={ids.user}>
            Username
          </label>
          <Input
            id={ids.user}
            value={username}
            autoComplete="off"
            onChange={(e) => setUsername(e.target.value)}
          />
        </div>
        <div className={FIELD}>
          <label className={FIELD_LABEL} htmlFor={ids.pass}>
            Password (12 or more)
          </label>
          <Input
            id={ids.pass}
            type="password"
            value={password}
            autoComplete="new-password"
            onChange={(e) => setPassword(e.target.value)}
          />
        </div>
        <div className={FIELD}>
          <label className={FIELD_LABEL} htmlFor={ids.role}>
            Role
          </label>
          <Picker
            id={ids.role}
            value={role}
            options={ROLE_OPTIONS}
            onChange={(v) => setRole(v as Role)}
          />
        </div>
      </div>
      <Button
        type="submit"
        variant="outline"
        className="self-start"
        disabled={busy || username === '' || password === ''}
      >
        Add
      </Button>
    </form>
  )
}
