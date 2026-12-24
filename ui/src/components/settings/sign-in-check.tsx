import { useState } from 'react'
import { testOidcIssuerFn } from '../../server/settings'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { SettingRow } from './parts'

/** Asks the sign-in at `issuer` the way an app does before it sends anybody there. */
export function SignInCheck({ issuer }: { issuer: string }) {
  const { run, busy, error, notice } = useAction()
  const [ms, setMs] = useState(0)
  const ask = () => {
    const from = performance.now()
    run(() => testOidcIssuerFn({ data: { issuer } }), {
      invalidate: false,
      onDone: () => setMs(Math.round(performance.now() - from)),
      notice: 'ok',
    })
  }
  return (
    <SettingRow
      name="Is signing in all right?"
      place="settings/accounts#Sign-in check"
      note={
        error !== null ? (
          <span className="text-danger-ink">{error}</span>
        ) : notice !== null ? (
          `Yes. It answered in ${String(ms)} ms`
        ) : (
          'Asks Pocket ID the way an app would'
        )
      }
    >
      <Button variant="outline" disabled={busy} onClick={ask}>
        {busy ? 'Asking…' : 'Try it'}
      </Button>
    </SettingRow>
  )
}
