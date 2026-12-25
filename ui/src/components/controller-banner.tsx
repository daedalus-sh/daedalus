import { type ReactNode, useEffect, useState } from 'react'
import type { ControllerLink } from '../host/controller/client'
import { useLink } from '../lib/client/link'
import { cn } from '../lib/cn'
import { since } from '../lib/format'
import { fetchControllerLinkFn } from '../server/shell'
import { Held, UNDER_TOP } from './held'
import { useNow, usePoll } from './poll'
import { Alert, AlertDescription } from './ui/alert'

// The one sentence for the most common failure on this box: the controller
// (the agent on the box) is not answering — every engine rebuild restarts it.
// Said once, above every page, so the boards that depend on it can say
// "unknown" instead of each guessing a verdict about the machines.
//
// Fetched on the client once the shell has mounted, then every few seconds;
// it lives in the shell, so a navigation neither remounts nor re-asks it.
// Nothing is drawn while the link holds, so there is no loading state to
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

  if (link?.state !== 'down') return null
  const at = Date.parse(link.since)
  return (
    <Alert variant="warning" className={cn('mb-8', UNDER_TOP)}>
      <AlertDescription className="[&_strong]:text-foreground [&_strong]:font-semibold">
        <p className="m-0">
          <strong>Your home does not answer</strong>
          {now !== null && `, ${since((now - at) / 1000)}`}: {link.error}. What your phones and
          computers do is not known until it is back.
        </p>
      </AlertDescription>
    </Alert>
  )
}
