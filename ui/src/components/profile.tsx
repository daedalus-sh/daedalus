import { ArrowUpRightIcon, PencilIcon } from 'lucide-react'
import { useRef, useState } from 'react'
import type { OperatorAccount, Profile, ProfilePatch, ProfileRead } from '../core/settings/types'
import { client } from '../lib/client'
import {
  lengthError,
  type PictureType,
  pictureFileError,
  usernameError,
} from '../lib/profile-fields'
import { mailAddressError } from '../lib/site-fields'
import { resetProfilePictureFn, saveProfileFn, uploadProfilePictureFn } from '../server/profile'
import { SignIn, useSession } from './access/frame'
import { OwnPassword } from './access/own-password'
import { Passkeys } from './access/passkeys'
import { RecoveryRows } from './access/recovery'
import { SessionNote } from './access/session-note'
import { leaveField } from './focus-back'
import { HAS_SESSION } from './in-browser'
import { AskFirst } from './settings/ask-first'
import { Letter, SettingRow, TextField } from './settings/parts'
import { ERROR_NOTE, Mono, NOTE_SHOWN, SECTIONS } from './settings/shared'
import { Disc, Bar as Grey } from './skeleton'
import { Button } from './ui/button'
import { useAction } from './use-action'
import { Section } from './viz'

// Settings › You: the person, their ways in, and the one account of theirs that is the server's.
//
// The name, the mail and the picture are Pocket ID's (core/settings/profile.ts): a save lands at once,
// with no Apply. The password and the recovery key are the controller's own (components/access).

export function ProfilePage({
  operator,
  profile,
}: {
  operator: OperatorAccount
  /** Null while Pocket ID is being asked. */
  profile: ProfileRead | null
}) {
  const [me] = useSession(HAS_SESSION)
  const role = me?.state === 'signed-in' ? me.role : null
  const account = profile?.ok === true ? profile.value : null
  return (
    <div className={SECTIONS}>
      {profile === null ? (
        <Asking />
      ) : profile.ok ? (
        <Person profile={profile.value} role={role} />
      ) : (
        <div className="flex flex-col items-start gap-4" data-place="settings#Profile">
          <p className={NOTE_SHOWN}>
            {HAS_SESSION && me !== undefined && me.state !== 'signed-in'
              ? 'Sign in to see your name, your mail and your picture.'
              : profile.reason}
          </p>
          {me?.state === 'signed-out' && <SignIn />}
        </div>
      )}

      <Section title="How you sign in" place="settings#Sign-in">
        <div>
          {account !== null && account.accountUrl !== '' && (
            <SettingRow name="Pocket ID" note="Its passkeys open every app at home.">
              <Button asChild variant="outline">
                <a href={account.accountUrl} target="_blank" rel="noreferrer">
                  Manage
                  <ArrowUpRightIcon />
                </a>
              </Button>
            </SettingRow>
          )}
          {!HAS_SESSION ? (
            <SettingRow
              name="Password and recovery key"
              note="Only a signed-in browser changes them."
            >
              <Button variant="outline" onClick={() => client.openWeb('/profile')}>
                Open in the browser
                <ArrowUpRightIcon />
              </Button>
            </SettingRow>
          ) : me?.state === 'signed-in' ? (
            <>
              <Passkeys username={me.username} />
              <OwnPassword />
              {me.role === 'owner' && <RecoveryRows />}
              <SettingRow name="This browser" note={<SessionNote me={me} />} />
            </>
          ) : (
            me !== undefined && (
              <SettingRow
                name="Password"
                note={
                  me.state === 'off'
                    ? (me.reason ?? 'Signing in with a password is not switched on.')
                    : 'This browser is not signed in with one.'
                }
              />
            )
          )}
        </div>
      </Section>

      <Section title="On the home computer" place="settings#On the home computer">
        <div>
          <SettingRow
            name="You are"
            note="Every app runs as this account. It is made by the site files, and changed there."
          >
            <span className="text-right text-body">
              {operator.user === '' ? 'Not known' : <Mono>{operator.user}</Mono>}
              {operator.group !== '' && (
                <span className="block text-ui text-muted-foreground">group {operator.group}</span>
              )}
            </span>
          </SettingRow>
        </div>
      </Section>
    </div>
  )
}

const FACE = 'flex items-start gap-9 max-rail:flex-col max-rail:items-center max-rail:gap-6'

function Asking() {
  return (
    <div className={FACE}>
      <Disc size={112} />
      <div className="grid w-full max-w-[34rem] gap-4 pt-1">
        <Grey h={36} />
        <Grey h={36} />
        <Grey h={36} />
      </div>
    </div>
  )
}

const ROLE = { owner: 'Owner', member: 'Member', guest: 'Guest' } as const

function standing(p: Profile, role: keyof typeof ROLE | null): string {
  const groups =
    p.groups.length === 0
      ? ''
      : `In the ${p.groups.length === 1 ? 'group' : 'groups'} ${p.groups.join(', ')}.`
  return [
    role === null ? '' : `${ROLE[role]} here.`,
    groups,
    p.isAdmin ? 'Looks after Pocket ID.' : '',
  ]
    .filter((s) => s !== '')
    .join(' ')
}

function Person({ profile: p, role }: { profile: Profile; role: keyof typeof ROLE | null }) {
  const fullName = [p.firstName, p.lastName].filter((s) => s !== '').join(' ')
  const name = p.displayName || fullName || p.username
  const locked = p.managedByLdap
  return (
    <div className={FACE} data-place="settings#Profile">
      <Picture profile={p} name={name} locked={locked} />
      <div className="w-full min-w-0 max-w-[34rem]" data-place="settings#Details">
        <div className="grid grid-cols-2 gap-x-4 gap-y-4 max-rail:grid-cols-1">
          <Saved
            field="firstName"
            label="First name"
            value={p.firstName}
            validate={lengthError(50)}
            disabled={locked}
          />
          <Saved
            field="lastName"
            label="Last name"
            value={p.lastName}
            validate={lengthError(50)}
            disabled={locked}
          />
          <Saved
            field="displayName"
            label="Shown as"
            value={p.displayName}
            placeholder={fullName}
            validate={lengthError(100)}
            disabled={locked}
          />
          <Saved
            field="username"
            label="User name"
            value={p.username}
            validate={usernameError}
            disabled={locked}
          />
          <div className="col-span-full">
            <Saved
              field="email"
              label="Mail"
              value={p.email}
              validate={mailAddressError}
              disabled={locked}
              hint="Each app has the new one the next time you sign in there."
            />
          </div>
        </div>
        <p className="m-0 mt-4 text-pretty text-ui text-muted-foreground">
          {locked
            ? 'This account comes from LDAP. Change it there.'
            : `${standing(p, role)} Saved when you leave a field.`}
        </p>
      </div>
    </div>
  )
}

async function toBase64(file: File): Promise<string> {
  const bytes = new Uint8Array(await file.arrayBuffer())
  let binary = ''
  // In slices: spreading a whole photo into one call overflows the stack.
  for (let i = 0; i < bytes.length; i += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000))
  }
  return btoa(binary)
}

function Picture({
  profile: p,
  name,
  locked,
}: {
  profile: Profile
  name: string
  locked: boolean
}) {
  const fileInput = useRef<HTMLInputElement>(null)
  // The picture's URL carries `pictureVersion`, which the server bumps on a change; the reload after
  // each call is what fetches it, here and in the bar.
  const { run, busy, error: refused, what } = useAction()
  const [asking, setAsking] = useState(false)
  const [problem, setProblem] = useState<string | null>(null)
  const error = problem ?? refused
  // The version that would not load: the letter stands in until there is another.
  const [broken, setBroken] = useState<number | null>(null)

  const onFile = (file: File | undefined) => {
    if (file === undefined) return
    const bad = pictureFileError(file.type, file.size)
    setProblem(bad)
    if (bad !== null) return
    run(
      async () =>
        uploadProfilePictureFn({
          data: { contentType: file.type as PictureType, base64: await toBase64(file) },
        }),
      { what: 'upload' },
    )
  }

  return (
    <div className="flex w-28 flex-none flex-col items-center gap-2" data-place="settings#Actions">
      <input
        ref={fileInput}
        type="file"
        accept="image/png,image/jpeg"
        className="sr-only"
        tabIndex={-1}
        aria-hidden
        onChange={(e) => {
          onFile(e.target.files?.[0])
          e.target.value = ''
        }}
      />
      <button
        type="button"
        disabled={locked || busy}
        onClick={() => fileInput.current?.click()}
        aria-label="Change your picture"
        title="PNG or JPEG, up to 5 MB"
        className="group relative size-28 cursor-pointer rounded-full border-0 bg-transparent p-0 disabled:cursor-not-allowed"
      >
        {broken === p.pictureVersion ? (
          <span className="block">
            <Letter name={name} size={112} />
          </span>
        ) : (
          <img
            onError={() => setBroken(p.pictureVersion)}
            src={client.picture(`profile-picture?v=${String(p.pictureVersion)}`)}
            alt={name}
            width={112}
            height={112}
            className={`size-28 rounded-full object-cover ${busy ? 'opacity-50' : ''}`}
          />
        )}
        {!locked && (
          <span className="absolute right-0.5 bottom-0.5 grid size-8 place-items-center rounded-full bg-raised text-foreground shadow-[0_0_0_3px_var(--background)] group-hover:bg-lifted">
            <PencilIcon className="size-4" />
          </span>
        )}
      </button>
      {!locked && (
        <Button variant="ghost" size="sm" disabled={busy} onClick={() => setAsking(true)}>
          {busy ? (what === 'upload' ? 'Changing it' : 'Removing it') : 'Remove'}
        </Button>
      )}
      <AskFirst
        asked={
          asking
            ? {
                title: 'Remove your picture?',
                detail: 'Pocket ID shows your initials in its place, here and in every app.',
                yes: 'Remove',
                go: () => {
                  setProblem(null)
                  run(() => resetProfilePictureFn())
                },
              }
            : null
        }
        onClose={() => setAsking(false)}
      />
      {error !== null && (
        <p role="alert" className={`${ERROR_NOTE} text-center`}>
          {error}
        </p>
      )}
    </div>
  )
}

type SavedProps = {
  field: keyof ProfilePatch
  label: string
  value: string
  validate: (v: string) => string | null
  disabled: boolean
  placeholder?: string
  hint?: string
}

/** Saves on blur or Enter; Escape puts the saved value back. */
function Saved(props: SavedProps) {
  // Keyed on the saved value: a save remounts the box with what Pocket ID now holds, and a refused
  // save, with its value unchanged, keeps what was typed.
  return <SavedInner key={props.value} {...props} />
}

function SavedInner({ field, value, validate, hint, ...rest }: SavedProps) {
  const [draft, setDraft] = useState(value)
  const { run, busy: saving, error: refused } = useAction()
  const local = validate(draft)
  const error = local ?? refused
  const commit = () => {
    const v = draft.trim()
    if (local !== null || v === value) return
    run(async () => {
      const patch: ProfilePatch = { [field]: v }
      await saveProfileFn({ data: patch })
    })
  }
  return (
    <TextField
      {...rest}
      type={field === 'email' ? 'email' : 'text'}
      value={draft}
      onValue={setDraft}
      aria-invalid={error !== null}
      hint={
        error !== null ? (
          <span role="alert" className="block text-danger-ink first-letter:uppercase">
            {error}
          </span>
        ) : saving ? (
          'Saving'
        ) : (
          hint
        )
      }
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === 'Enter' && local === null) leaveField(e.currentTarget)
        if (e.key === 'Escape' && draft !== value) {
          e.preventDefault()
          setDraft(value)
        }
      }}
    />
  )
}
