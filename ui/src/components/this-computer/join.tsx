import { ArrowUpRightIcon } from 'lucide-react'
import { useId, useState } from 'react'
import { ERROR_NOTE } from '../settings/shared'
import { INPUT_MONO } from '../tokens'
import { Button } from '../ui/button'
import { Input } from '../ui/input'
import { Switch } from '../ui/switch'
import { Meet } from './meet'
import type { Here } from './use-computer'
import { canSignIn, isJoined, linkWords } from './words'

/**
 * One field for both texts the server gives: the line that joins this computer, and the link that
 * lets this app show the server's pages.
 */
export function JoinForm({ here }: { here: Here }) {
  const { c } = here
  const field = useId()
  const away = useId()
  const [text, setText] = useState('')
  const [tunnel, setTunnel] = useState(false)
  const [byHand, setByHand] = useState(false)
  const link = linkWords(c)

  if (c.joining?.step === 'asking' || c.joining?.step === 'waiting')
    return (
      <div className="flex flex-col items-start gap-3">
        {c.joining.step === 'waiting' ? (
          <>
            <p className="m-0 text-title tabular-nums">{c.joining.digits}</p>
            <p className="m-0 text-body text-muted-foreground">
              Daedalus shows the same six digits in Computers › Add and manage. If they match,
              approve it there, and choose whether this app can look, or look and act.
            </p>
          </>
        ) : (
          <p className="m-0 text-body text-muted-foreground">Asking your home…</p>
        )}
        <div className="flex flex-wrap items-center gap-2">
          {c.joining.step === 'waiting' && <OpenManage here={here} />}
          <Button
            variant="outline"
            disabled={here.busy}
            onClick={() => here.ask({ do: 'cancel_join' })}
          >
            Cancel the request
          </Button>
        </div>
      </div>
    )
  if (c.meet !== null && c.meet.stage !== 'ended') return <Meet here={here} meet={c.meet} />
  if (canSignIn(c) && !byHand)
    return (
      <div className="flex flex-col items-start gap-4">
        <div className="flex flex-wrap items-center gap-2">
          <Button disabled={here.busy} onClick={() => here.ask({ do: 'let_in', tunnel: false })}>
            Sign in <ArrowUpRightIcon />
          </Button>
          <Button variant="ghost" onClick={() => setByHand(true)}>
            Use a code
          </Button>
        </div>
        {c.joining?.step === 'failed' && <p className={ERROR_NOTE}>{c.joining.why}</p>}
      </div>
    )
  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault()
        void here.join(text, tunnel).then((ok) => {
          if (ok) setText('')
        })
      }}
    >
      {isJoined(c) && link.tone !== 'ok' && (
        <p className="m-0 text-body">
          {link.title}. <span className="text-muted-foreground">{link.sub}</span>
        </p>
      )}
      <label htmlFor={field} className="flex flex-col gap-2 text-ui text-muted-foreground">
        The code, or what your home gave you
        <Input
          id={field}
          value={text}
          autoFocus
          autoComplete="off"
          spellCheck={false}
          className={INPUT_MONO}
          onChange={(e) => setText(e.target.value)}
        />
      </label>
      {c.platform !== 'windows' && text.trim().startsWith('daedalus://') && (
        <label htmlFor={away} className="flex items-center gap-3 text-body">
          <Switch id={away} checked={tunnel} onCheckedChange={setTunnel} />
          Reach your home away from home too
        </label>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <Button type="submit" disabled={here.busy || text.trim() === ''}>
          {isJoined(c) ? (here.busy ? 'Signing in' : 'Sign in') : here.busy ? 'Joining' : 'Join'}
        </Button>
        <OpenManage here={here} />
      </div>
      {c.joining?.step === 'failed' && <p className={ERROR_NOTE}>{c.joining.why}</p>}
      {c.meet?.why !== undefined && <p className={ERROR_NOTE}>It did not join: {c.meet.why}.</p>}
    </form>
  )
}

/** The server's page where a computer is added and let in, once this app knows its address. */
function OpenManage({ here }: { here: Here }) {
  if (here.c.boxUrl === null) return null
  return (
    <Button
      type="button"
      variant="outline"
      onClick={() => here.ask({ do: 'open_box', path: '/computers/manage' })}
    >
      Open Add and manage <ArrowUpRightIcon />
    </Button>
  )
}
