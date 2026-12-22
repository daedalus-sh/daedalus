import { createFileRoute } from '@tanstack/react-router'
import { LogOutIcon } from 'lucide-react'
import { useEffect } from 'react'
import { AccessCard, Off, useSession, Waiting } from '../components/access/frame'
import { OwnPassword } from '../components/access/own-password'
import { People } from '../components/access/people'
import { RecoveryPanel } from '../components/access/recovery'
import { Until } from '../components/ago'
import { ERROR_NOTE, Mono, NOTE_SHOWN } from '../components/settings/shared'
import { Button } from '../components/ui/button'
import { useAction } from '../components/use-action'
import { post } from '../lib/browser-sign-in'
import { duration } from '../lib/format'

// The account on the controller's own sign-in (wave 6.4.2): who this browser
// is, when its session ends, sign-out, a new password, and for an owner
// everyone else and their own recovery (wave 6.4.4). A browser with no
// session of the controller's is sent to /access/sign-in.

export const Route = createFileRoute('/access/')({ component: AccountPage })

function AccountPage() {
  const [me, reload] = useSession()
  const { run, busy, error } = useAction()
  useEffect(() => {
    if (me?.state === 'signed-out') window.location.assign('/access/sign-in')
  }, [me])

  const signOut = () =>
    run(() => post('sign-out'), {
      invalidate: false,
      onDone: () => window.location.assign('/access/sign-in'),
    })

  return (
    <AccessCard title="Account" wide={me?.state === 'signed-in' && me.role === 'owner'}>
      {me === undefined || me.state === 'signed-out' ? (
        <Waiting />
      ) : me.state === 'off' ? (
        <Off reason={me.reason} />
      ) : (
        <>
          <div className="flex items-center justify-between gap-3 rounded-xl border border-hairline bg-surface-raised px-3.5 py-2.5">
            <div className="flex min-w-0 flex-col gap-1">
              <p className={NOTE_SHOWN}>
                Signed in as <Mono>{me.username}</Mono>, {me.role}.
              </p>
              <p className="m-0 text-[0.75rem] text-muted-foreground">
                This session ends in at most <Until at={me.expiresAt * 1000} />, or after{' '}
                {duration(me.limits.idleSeconds)} unused.
              </p>
            </div>
            <Button variant="outline" size="sm" disabled={busy} onClick={signOut}>
              <LogOutIcon aria-hidden="true" />
              Sign out
            </Button>
          </div>
          {error !== null && <p className={ERROR_NOTE}>{error}</p>}
          <OwnPassword />
          {me.role === 'owner' && <People onChanged={reload} />}
          {me.role === 'owner' && <RecoveryPanel />}
        </>
      )}
    </AccessCard>
  )
}
