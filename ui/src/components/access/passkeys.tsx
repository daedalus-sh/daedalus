import { useCallback, useEffect, useState } from 'react'
import { post } from '../../lib/browser-sign-in'
import { makePasskey, TAKES_PASSKEYS, type WaysIn, waysIn } from '../../lib/passkey'
import { Ago } from '../ago'
import { SettingRow } from '../settings/parts'
import { ERROR_NOTE } from '../settings/shared'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { proven, useProof } from './proof'

/** A person's own passkeys: one more for another computer, and one taken away. */
export function Passkeys({ username }: { username: string }) {
  const [ways, setWays] = useState<WaysIn | null>(null)
  const [adding, setAdding] = useState(false)
  const { run, busy, error, what } = useAction()
  const load = useCallback(() => waysIn().then(setWays), [])
  useEffect(() => void load().catch(() => undefined), [load])
  if (ways === null || (!TAKES_PASSKEYS && ways.passkeys.length === 0)) return null
  const { passkeys } = ways
  return (
    <>
      <SettingRow
        name="Passkeys"
        place="settings#Passkeys"
        note={
          <>
            {passkeys.length === 0
              ? 'Sign in with your finger, your face or this computer’s own password.'
              : 'Each opens your home without a password.'}
            {error !== null && <p className={ERROR_NOTE}>{error}</p>}
          </>
        }
      >
        {TAKES_PASSKEYS && !adding && (
          <Button variant="outline" onClick={() => setAdding(true)}>
            Add one
          </Button>
        )}
      </SettingRow>
      {adding && (
        <AddPasskey
          username={username}
          known={passkeys.map((p) => p.id)}
          onDone={() => {
            setAdding(false)
            void load()
          }}
        />
      )}
      {passkeys.map((p) => (
        <SettingRow
          key={p.id}
          name={
            <span className="font-normal">
              Made <Ago at={p.createdAt * 1000} />
            </span>
          }
          note={p.usedAt === null ? 'Not used since' : <Used at={p.usedAt} />}
        >
          <Button
            variant="ghost"
            disabled={busy || (passkeys.length === 1 && !ways.password)}
            onClick={() =>
              run(() => post('passkey/remove', { id: p.id }), {
                what: p.id,
                invalidate: false,
                onDone: load,
              })
            }
          >
            {busy && what === p.id ? 'Removing' : 'Remove'}
          </Button>
        </SettingRow>
      ))}
    </>
  )
}

const Used = ({ at }: { at: number }) => (
  <>
    Used <Ago at={at * 1000} />
  </>
)

function AddPasskey({
  username,
  known,
  onDone,
}: {
  username: string
  known: string[]
  onDone: () => void
}) {
  const proof = useProof()
  const { run, busy, error } = useAction()
  return (
    <form
      className="flex flex-col items-start gap-3 pb-4"
      onSubmit={(e) => {
        e.preventDefault()
        run(
          () =>
            proven(proof, async (password) => {
              const passkey = await makePasskey(username, { known })
              if (typeof passkey !== 'string') return passkey
              return post('passkey/add', { password, passkey })
            }),
          { invalidate: false, onDone },
        )
      }}
    >
      {proof.field}
      <div className="flex gap-2">
        <Button type="submit" disabled={busy || !proof.ready}>
          {busy ? 'Making it' : 'Make a passkey'}
        </Button>
        <Button type="button" variant="ghost" onClick={onDone}>
          Not now
        </Button>
      </div>
      {error !== null && <p className={ERROR_NOTE}>{error}</p>}
    </form>
  )
}
