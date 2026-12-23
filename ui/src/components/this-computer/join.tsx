import { useId, useState } from 'react'
import { ERROR_NOTE, NOTE_SHOWN, Section } from '../settings/shared'
import { INPUT_MONO } from '../tokens'
import { Button } from '../ui/button'
import { Input } from '../ui/input'
import { Switch } from '../ui/switch'
import type { Here } from './use-computer'
import { isJoined } from './words'

// One field for both texts the box gives: the line that joins this computer,
// and the link that lets this app show the box's screens.

export function Join({ here, removed }: { here: Here; removed: boolean }) {
  const { c } = here
  const field = useId()
  const away = useId()
  const [text, setText] = useState('')
  const [tunnel, setTunnel] = useState(false)
  const joined = isJoined(c)

  if (c.joining?.step === 'asking' || c.joining?.step === 'waiting')
    return (
      <Section title="Letting this app in">
        {c.joining.step === 'waiting' ? (
          <>
            <p className="m-0 font-mono text-[2rem] tracking-[0.12em]">{c.joining.digits}</p>
            <p className={NOTE_SHOWN}>
              Daedalus shows the same six digits in Devices › Add and manage. If they match, approve
              it there and choose whether this app can look, or look and act.
            </p>
          </>
        ) : (
          <p className={NOTE_SHOWN}>Asking the box…</p>
        )}
        <Button
          size="sm"
          variant="outline"
          className="self-start"
          onClick={() => here.ask({ do: 'cancel_join' })}
        >
          Cancel
        </Button>
      </Section>
    )
  return (
    <Section
      title={joined ? 'Let this app in' : 'Join a box'}
      description={
        joined
          ? 'This computer has joined. To show the box’s screens here, add a device in Daedalus, Devices › Add and manage, and paste its link.'
          : 'In Daedalus, open Devices › Add and manage and add this computer. Paste what it gives you here.'
      }
    >
      {removed && (
        <p className={ERROR_NOTE}>
          The box no longer knows this app: its device was removed. Let it in again.
        </p>
      )}
      <form
        className="flex flex-col gap-3"
        onSubmit={(e) => {
          e.preventDefault()
          void here.join(text, tunnel).then((ok) => {
            if (ok) setText('')
          })
        }}
      >
        <label htmlFor={field} className="text-ui text-muted-foreground">
          What the box gave you
        </label>
        <Input
          id={field}
          value={text}
          autoFocus
          autoComplete="off"
          spellCheck={false}
          className={INPUT_MONO}
          onChange={(e) => setText(e.target.value)}
        />
        {c.platform !== 'windows' && text.trim().startsWith('daedalus://') && (
          <label htmlFor={away} className="flex items-center gap-3 text-ui">
            <Switch id={away} checked={tunnel} onCheckedChange={setTunnel} />
            Reach the box away from home too
          </label>
        )}
        <div className="flex flex-wrap gap-2">
          <Button type="submit" disabled={here.busy || text.trim() === ''}>
            {joined ? 'Let in' : 'Join'}
          </Button>
          {c.boxUrl !== null && (
            <Button
              type="button"
              variant="outline"
              onClick={() => here.ask({ do: 'open_machine' })}
            >
              Open Devices › Add and manage
            </Button>
          )}
        </div>
      </form>
      {c.joining?.step === 'failed' && <p className={ERROR_NOTE}>{c.joining.why}</p>}
    </Section>
  )
}
