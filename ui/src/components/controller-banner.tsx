import { type ReactNode, useEffect, useState } from 'react'
import type { ControllerLink } from '../host/controller/client'
import { useLink } from '../lib/client/link'
import { controllerSkew } from '../lib/controller-version'
import { since } from '../lib/format'
import { fetchControllerLinkFn } from '../server/shell'
import { Held } from './held'
import { useNow, usePoll } from './poll'
import { Alert, AlertDescription } from './ui/alert'

// The one sentence for the most common failure on this box: the controller
// (the agent on the box) is not answering — every engine rebuild restarts it.
// Said once, above every page, so the boards that depend on it can say
// "unknown" instead of each guessing a verdict about the machines. And the
// one for a controller that answers in another release than the one this
// app was built beside (lib/controller-version.ts).
//
// Fetched on the client once the shell has mounted, then every few seconds;
// it lives in the shell, so a navigation neither remounts nor re-asks it.
// Nothing is drawn while the link holds and agrees, so there is no loading state to
// flash.

const POLL_MS = 10_000

// A read that fails keeps the last answer: the banner is not the page's to break.
const read = (set: (l: ControllerLink) => void) =>
  fetchControllerLinkFn().then(set, () => undefined)

export function ControllerBanner() {
  return <Held>{useBanner()}</Held>
}

function useBanner(): ReactNode {
  const [link, setLink] = useState<ControllerLink | null>(null)
  useEffect(() => {
    void read(setLink)
  }, [])
  usePoll(() => read(setLink), POLL_MS, true)
  const now = useNow(link?.state === 'down')
  // The connection notice says it already, and better.
  if (useLink().at !== 'here') return null

  if (link?.state === 'connected') {
    const skew = controllerSkew(link.version)
    if (skew === null) return null
    return (
      <Alert variant="warning" className="mb-8">
        <AlertDescription className="[&_strong]:text-foreground [&_strong]:font-semibold">
          <p className="m-0">
            <strong>The server is on another version</strong>: it runs {skew.runs}, and these pages
            were made for {skew.ships}. Updating the engine brings them together.
          </p>
        </AlertDescription>
      </Alert>
    )
  }
  if (link?.state !== 'down') return null
  const at = Date.parse(link.since)
  return (
    <Alert variant="warning" className="mb-8">
      <AlertDescription className="[&_strong]:text-foreground [&_strong]:font-semibold">
        <p className="m-0">
          <strong>The server does not answer</strong>
          {now !== null && `, ${since((now - at) / 1000)}`}: {link.error}. What your devices do is
          not known until it is back.
        </p>
      </AlertDescription>
    </Alert>
  )
}
