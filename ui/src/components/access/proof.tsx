import { type ReactNode, useCallback, useEffect, useId, useState } from 'react'
import type { Refused } from '../../lib/browser-sign-in'
import { passkeyWord, TAKES_PASSKEYS, waysIn } from '../../lib/passkey'
import { HAS_SESSION } from '../in-browser'
import { FIELD_LABEL } from '../settings/shared'
import { Input } from '../ui/input'
import { FIELD } from './frame'

// "It is really you": what counts is asked again, so that a page left open on a shared screen is not
// enough. A person with a passkey uses that, anybody else types their password.

const ASKS = TAKES_PASSKEYS && HAS_SESSION

export type Proof = {
  /** The password's field; null where a passkey is asked for instead. */
  field: ReactNode
  /** There is something to send. */
  ready: boolean
  /** What stands for the password, or why there is none. */
  give: () => Promise<string | Refused>
}

export function useProof({
  autoFocus = false,
  className = 'h-9 w-64',
}: {
  autoFocus?: boolean
  className?: string
} = {}): Proof {
  const id = useId()
  const [password, setPassword] = useState('')
  const [passkey, setPasskey] = useState<boolean | null>(ASKS ? null : false)
  const [both, setBoth] = useState(false)
  useEffect(() => {
    if (!ASKS) return
    waysIn()
      .then((ways) => {
        setPasskey(ways.passkeys.length > 0)
        setBoth(ways.password)
      })
      .catch(() => setPasskey(false))
  }, [])

  const give = useCallback(
    async () => (passkey === true ? passkeyWord() : password),
    [passkey, password],
  )
  if (passkey === null) return { field: null, ready: false, give }
  if (passkey)
    return {
      ready: true,
      give,
      field: both ? (
        <button
          type="button"
          className="cursor-pointer border-0 bg-transparent p-0 text-ui text-muted-foreground underline decoration-faint underline-offset-[3px] hover:text-foreground"
          onClick={() => setPasskey(false)}
        >
          Use my password instead
        </button>
      ) : null,
    }
  return {
    ready: password !== '',
    give,
    field: (
      <div className={FIELD}>
        <label className={FIELD_LABEL} htmlFor={id}>
          Your password
        </label>
        <Input
          id={id}
          type="password"
          value={password}
          autoComplete="current-password"
          autoFocus={autoFocus}
          className={className}
          onChange={(e) => setPassword(e.target.value)}
        />
      </div>
    ),
  }
}

/** `send` with the proof, or the reason there is none. */
export const proven = async <T,>(
  proof: Proof,
  send: (password: string) => Promise<T>,
): Promise<T | Refused> => {
  const password = await proof.give()
  return typeof password === 'string' ? send(password) : password
}
