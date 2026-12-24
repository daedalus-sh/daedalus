import { useState } from 'react'
import { type Person, post, type Role } from '../../lib/browser-sign-in'
import { useShown } from '../../lib/shown'
import { DAY, LocalTime } from '../ago'
import { SidePanel } from '../parts/panel'
import { type Asked, AskFirst } from '../settings/ask-first'
import { Letter, SettingRow, TextField } from '../settings/parts'
import { ERROR_NOTE, NOTE_SHOWN } from '../settings/shared'
import { AskDialog, DialogCancel, DialogFoot, PanelFacts, PanelPart } from '../settings/side-panel'
import { Button } from '../ui/button'
import { Picker } from '../ui/picker'
import { Switch } from '../ui/switch'
import { useAction } from '../use-action'

// One person of Settings › People: what they may do, where they are signed in, and their Pocket ID.

export const ROLES: { value: Role; label: string; may: string }[] = [
  { value: 'owner', label: 'Owner', may: 'Everything' },
  {
    value: 'member',
    label: 'Member',
    may: 'Their own name, mail and password; nothing of the server',
  },
  { value: 'guest', label: 'Guest', may: 'Sign in, and nothing more yet' },
]
export const roleOf = (r: Role) => ROLES.find((x) => x.value === r) as (typeof ROLES)[number]

export const devices = (n: number) =>
  n === 0 ? 'Nowhere' : n === 1 ? 'One browser' : `${n} browsers`

export function PersonPanel({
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
  onChanged: () => Promise<void>
}) {
  const { run, busy, error, notice, what, clear } = useAction()
  const [linking, setLinking] = useState(false)
  const [asked, setAsked] = useState<Asked | null>(null)
  const [may, showMay] = useShown(!p.disabled, busy, error !== null)
  const act = (path: string, body: Record<string, string>, said: string, out = false) =>
    run(() => post(path, { username: p.username, ...body }), {
      what: path,
      invalidate: false,
      notice: said,
      onDone: () => (out ? window.location.assign('/access/sign-in') : onChanged()),
    })
  const wrong = (...paths: string[]) => error !== null && what !== null && paths.includes(what)
  const doing = (path: string) => busy && what === path
  const off = () => {
    showMay(false)
    act('people/disable', {}, 'Signed out, and may not sign in.', self)
  }
  return (
    <SidePanel
      over="Person"
      face={<Letter name={p.username} size={48} />}
      title={p.username}
      state={p.disabled ? 'May not sign in' : roleOf(p.role).label}
      onClose={onClose}
      onStep={onStep}
      actions={
        <>
          {p.pocketId === null ? (
            <Button
              variant="outline"
              disabled={busy}
              onClick={() => {
                clear()
                setLinking(true)
              }}
            >
              Link to Pocket ID
            </Button>
          ) : (
            <Button
              variant="outline"
              disabled={busy}
              onClick={() =>
                setAsked({
                  title: `Unlink ${p.username} from Pocket ID?`,
                  detail:
                    'Their name, mail and picture there no longer show here. To link it again you need the number of the account.',
                  yes: 'Unlink',
                  go: () => act('people/pocket-id/unlink', {}, 'Not linked to Pocket ID any more.'),
                })
              }
            >
              {doing('people/pocket-id/unlink') ? 'Unlinking' : 'Unlink'}
            </Button>
          )}
          <Button
            variant="destructive"
            disabled={busy || p.sessions === 0}
            onClick={() =>
              setAsked({
                title: self ? 'Sign out everywhere?' : `Sign ${p.username} out everywhere?`,
                detail: self
                  ? 'You sign in again in each browser, this one too.'
                  : 'They sign in again in each browser.',
                yes: 'Sign out',
                go: () => act('people/revoke', {}, `${p.username} is signed out everywhere.`, self),
              })
            }
          >
            {doing('people/revoke') ? 'Signing out' : 'Sign out everywhere'}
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
        <SettingRow
          name="Role"
          note={
            wrong('people/role') ? (
              <span role="alert" className="text-danger-ink">
                {error}
              </span>
            ) : (
              roleOf(p.role).may
            )
          }
        >
          <Picker
            value={p.role}
            options={ROLES.map(({ value, label }) => ({ value, label }))}
            aria-label={`Role of ${p.username}`}
            disabled={busy}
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
          note={
            wrong('people/enable', 'people/disable') ? (
              <span role="alert" className="text-danger-ink">
                {error}
              </span>
            ) : self ? (
              'This is you: turning it off signs you out.'
            ) : (
              'Off signs them out at once.'
            )
          }
        >
          <Switch
            aria-label={`${p.username} may sign in`}
            checked={may}
            disabled={busy}
            onCheckedChange={(on) => {
              if (on) {
                showMay(true)
                act('people/enable', {}, 'May sign in again.')
              } else if (self)
                setAsked({
                  title: 'Turn yourself off?',
                  detail: 'You are signed out now, and only another owner can let you in again.',
                  yes: 'Turn off',
                  go: off,
                })
              else off()
            }}
          />
        </SettingRow>
      </PanelPart>
      <div aria-live="polite" className="mt-3">
        {wrong('people/revoke', 'people/pocket-id/unlink') && <p className={ERROR_NOTE}>{error}</p>}
        {notice !== null && <p className={NOTE_SHOWN}>{notice}</p>}
      </div>
      {linking && (
        <LinkPerson
          person={p}
          onClose={() => setLinking(false)}
          onDone={async () => {
            await onChanged()
            setLinking(false)
          }}
        />
      )}
      <AskFirst asked={asked} onClose={() => setAsked(null)} />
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
  onDone: () => Promise<void>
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
          <DialogCancel />
          <Button type="submit" disabled={busy || subject.trim() === ''}>
            {busy ? 'Linking' : 'Link'}
          </Button>
        </DialogFoot>
      </form>
    </AskDialog>
  )
}
