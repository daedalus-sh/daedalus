import { ExternalLinkIcon } from 'lucide-react'
import { type ReactNode, useCallback, useEffect, useState } from 'react'
import { client } from '../../../lib/client'
import type { Computer, ShownCode } from '../../../lib/client/computer'
import { ERROR_NOTE } from '../../settings/shared'
import { Button } from '../../ui/button'
import { useAction } from '../../use-action'
import { Code, LINE, Panel, Plain } from './meet'

// The home's code in the app, which has no signed-in browser's session: this computer asks its home
// for the code, and whose the newcomer is gets said in the browser, with the password.

export function AppCode({
  computer,
  on,
  off,
}: {
  computer: Computer
  /** What stands under the code, and in its place while there can be none. */
  on: ReactNode
  off: ReactNode
}) {
  const [shown, setShown] = useState<ShownCode | null>(null)
  const { run, busy, error } = useAction()
  useEffect(() => {
    computer.code(false).then(setShown, () => undefined)
  }, [computer])
  const show = useCallback(
    () => run(() => computer.code(true), { invalidate: false, onDone: setShown }),
    [run, computer],
  )
  if (shown === null || !shown.on) return off
  return (
    <>
      <Panel>
        {shown.code === undefined || shown.until === undefined ? (
          <Plain title="Add a computer or a phone">
            <p className={LINE}>You get a code to type or scan there. It works once.</p>
            <Button disabled={busy} onClick={show}>
              {busy ? 'Making a code' : 'Show a code'}
            </Button>
            {(error ?? shown.why) != null && <p className={ERROR_NOTE}>{error ?? shown.why}</p>}
          </Plain>
        ) : (
          <Code
            code={shown.code}
            link={shown.link ?? null}
            until={shown.until}
            onOver={() => setShown({ on: true })}
          >
            <p className={LINE}>Then say in the browser whose it is. That takes your password.</p>
            <Button variant="outline" onClick={() => client.openWeb('/computers/manage')}>
              Open in the browser
              <ExternalLinkIcon />
            </Button>
          </Code>
        )}
      </Panel>
      {on}
    </>
  )
}
