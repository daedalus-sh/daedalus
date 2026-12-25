import { createFileRoute } from '@tanstack/react-router'
import { useEffect } from 'react'
import { Gate, GateError, GateLinks, Off, useSession, Waiting } from '../components/access/frame'
import { OwnPassword } from '../components/access/own-password'
import { Passkeys } from '../components/access/passkeys'
import { RecoveryRows } from '../components/access/recovery'
import { SessionNote } from '../components/access/session-note'
import { SettingRow } from '../components/settings/parts'
import { Button } from '../components/ui/button'
import { useAction } from '../components/use-action'
import { post } from '../lib/browser-sign-in'
import { isOwnHome } from '../lib/operation'

// Who this browser is, outside the frame: for a person who may not open the app's own pages, and for
// an owner the day those do not open. Settings holds the same rows, and everyone else.

export const Route = createFileRoute('/access/')({ component: AccountPage })

const MAY = {
  owner: 'Owner. You may do everything here.',
  member: 'Member. For now this page is all you may change.',
  guest: 'Guest. You may sign in, and nothing more yet.',
} as const

function AccountPage() {
  const [me] = useSession()
  const { run, busy, error } = useAction()
  useEffect(() => {
    if (me?.state === 'signed-out') window.location.assign('/access/sign-in')
  }, [me])

  if (me === undefined || me.state !== 'signed-in')
    return <Gate title="You">{me?.state === 'off' ? <Off reason={me.reason} /> : <Waiting />}</Gate>
  return (
    <Gate title={me.username} lede={MAY[me.role]} wide>
      <Button asChild size="lg" className="mx-auto min-w-64">
        <a href="/">Open Daedalus</a>
      </Button>
      <div className="mt-6 text-left">
        <Passkeys username={me.username} />
        <OwnPassword />
        {me.role === 'owner' && <RecoveryRows />}
        <SettingRow
          name="This browser"
          note={
            <>
              <SessionNote me={me} />
              <GateError>{error}</GateError>
            </>
          }
        >
          <Button
            variant="outline"
            disabled={busy}
            onClick={() =>
              run(() => post('sign-out'), {
                invalidate: false,
                onDone: () => window.location.assign('/access/sign-in'),
              })
            }
          >
            {busy ? 'Signing out' : 'Sign out'}
          </Button>
        </SettingRow>
      </div>
      {me.role === 'owner' && !isOwnHome() && (
        <GateLinks>
          <a href="/settings?tab=people">Everyone else is in Settings</a>
        </GateLinks>
      )}
    </Gate>
  )
}
