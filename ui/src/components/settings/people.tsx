import { ArrowUpRightIcon } from 'lucide-react'
import { client } from '../../lib/client'
import { SignIn, useSession } from '../access/frame'
import { People } from '../access/people'
import { HAS_SESSION } from '../in-browser'
import { Button } from '../ui/button'
import { NOTE_SHOWN } from './shared'

/** Settings › People. The list is the controller's own sign-in's, which a browser's session opens. */
export function PeoplePage({
  adding,
  onAdding,
}: {
  adding: boolean
  onAdding: (open: boolean) => void
}) {
  const [me] = useSession(HAS_SESSION)
  if (!HAS_SESSION)
    return (
      <div className="flex flex-col items-start gap-4">
        <p className={NOTE_SHOWN}>Who may do what is changed in a signed-in browser.</p>
        <Button variant="outline" onClick={() => client.openWeb('/settings?tab=people')}>
          Open in the browser
          <ArrowUpRightIcon />
        </Button>
      </div>
    )
  if (me === undefined) return null
  if (me.state !== 'signed-in')
    return (
      <div className="flex flex-col items-start gap-4">
        <p className={NOTE_SHOWN}>
          {me.state === 'off'
            ? (me.reason ?? 'Signing in with a password is not switched on for this Daedalus.')
            : 'This browser is not signed in.'}
        </p>
        {me.state === 'signed-out' && <SignIn />}
      </div>
    )
  if (me.role !== 'owner')
    return <p className={NOTE_SHOWN}>Only an owner sees who else may come in.</p>
  return <People me={me} adding={adding} onAdding={onAdding} />
}
