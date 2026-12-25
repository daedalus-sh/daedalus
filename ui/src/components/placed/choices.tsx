import { Link } from '@tanstack/react-router'
import { type ReactNode, useState } from 'react'
import type { PlacedApp } from '../../host/controller/generated'
import { forgetAppPlaceFn, putAppFn, takeAppOffFn } from '../../server/placing'
import { type Asked, AskFirst } from '../settings/ask-first'
import { deviceTo } from '../shell/open'
import { Button } from '../ui/button'
import { useAction } from '../use-action'

/** What a person can do with an app on another computer. What happens to its data is said first. */
export function Choices({
  p,
  newer = false,
  link = false,
  onChanged,
}: {
  p: PlacedApp
  /** There is another version than the one that runs. */
  newer?: boolean
  /** A way to the page of its computer, where the app is opened. */
  link?: boolean
  onChanged: () => unknown
}) {
  const { run, busy, error, what } = useAction()
  const [asked, setAsked] = useState<Asked | null>(null)
  const { app, name, computerName: on } = p
  const put = () =>
    run(() => putAppFn({ data: { app, computer: p.computer, values: {} } }), {
      onDone: onChanged,
      what: 'put',
    })
  const off = (gone: boolean) =>
    run(() => takeAppOffFn({ data: { app, delete: gone } }), {
      onDone: onChanged,
      what: gone ? 'delete' : 'off',
    })
  const button = (id: string, label: string, doing: string, go: () => void): ReactNode => (
    <Button size="sm" variant="outline" disabled={busy} onClick={go}>
      {busy && what === id ? doing : label}
    </Button>
  )
  const deleting = () =>
    setAsked({
      title: `Delete ${name} and its data?`,
      detail: `Everything ${name} keeps on ${on} goes with it. There is no copy, and it cannot be brought back.`,
      yes: 'Delete it',
      go: () => off(true),
    })
  return (
    <>
      <div className="flex flex-wrap items-center gap-2">
        {p.gone ? (
          button('forget', 'Choose another computer', 'Letting go', () =>
            setAsked({
              title: `Give up what ${name} kept on ${on}?`,
              detail: `${name} starts empty on the computer you choose. What it kept stays on ${on}, and Daedalus cannot reach it there.`,
              yes: 'Give it up',
              go: () =>
                run(() => forgetAppPlaceFn({ data: { app } }), {
                  onDone: onChanged,
                  what: 'forget',
                }),
            }),
          )
        ) : p.now === 'refused' ? (
          button('put', 'Try again', 'Asking it', put)
        ) : p.now === 'off' ? (
          <>
            {button('put', 'Run it again', 'Asking it', put)}
            {button('delete', 'Delete its data', 'Asking it', deleting)}
          </>
        ) : p.now === 'leaving' ? null : (
          <>
            {link && p.now === 'runs' && (
              <Button asChild size="sm" variant="outline">
                <Link {...deviceTo(p.computer, 'work')}>Where to open it</Link>
              </Button>
            )}
            {newer && button('put', 'Update', 'Asking it', put)}
            {button('off', p.sent || p.data ? 'Take it off' : 'Leave it', 'Asking it', () =>
              p.sent || p.data
                ? setAsked({
                    title: `Take ${name} off ${on}?`,
                    detail: `It stops there. Its data stays on ${on}, and ${name} has it again when you run it there again.`,
                    yes: 'Take it off',
                    go: () => off(false),
                  })
                : off(false),
            )}
            {p.data && button('delete', 'Delete it and its data', 'Asking it', deleting)}
          </>
        )}
      </div>
      {error !== null && (
        <p role="alert" className="mt-2 mb-0 text-danger-ink text-ui">
          {error}
        </p>
      )}
      <AskFirst asked={asked} onClose={() => setAsked(null)} />
    </>
  )
}
