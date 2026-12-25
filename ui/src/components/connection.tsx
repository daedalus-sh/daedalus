import { Link, useRouterState } from '@tanstack/react-router'
import { type ReactNode, useEffect, useState } from 'react'
import { client } from '../lib/client'
import { hasOwnPage, thisDevice } from '../lib/client/device'
import { type Link as ServerLink, useLink } from '../lib/client/link'
import type { Trouble } from '../lib/client/types'
import { WAITS_ID } from '../lib/client/waits'
import { cn } from '../lib/cn'
import { look } from '../lib/operation'
import { Held, UNDER_TOP } from './held'
import { OwnTheme, THIS_COMPUTER } from './this-computer/frame'
import { useOwn } from './this-computer/own'
import { Button } from './ui/button'

// What the app says when the server is not there: one notice above the page
// when it has something to show, and a page of its own when it has not. Each
// reason is its own sentence, with what is being done about it.

type Words = { title: string; doing: string }

function troubleWords(trouble: Trouble | null): Words {
  switch (trouble) {
    case 'offline':
      return {
        title: `${thisDevice()} is offline`,
        doing: 'Daedalus connects by itself when there is a network.',
      }
    case 'tunnel':
      return {
        title: 'Your home cannot be reached from here',
        doing: 'Daedalus keeps trying the way home.',
      }
    case 'wifi':
      return {
        title: 'Your home cannot be reached from here',
        doing: 'It answers on its own Wi-Fi, while its computer is awake. Daedalus keeps trying.',
      }
    case 'removed':
      return {
        title: `${thisDevice()} was removed`,
        doing: 'Your home no longer lets it in, and what it kept here is gone.',
      }
    default:
      return {
        title: 'Your home does not answer',
        doing: 'It may be off or restarting. Daedalus keeps trying.',
      }
  }
}

const UPDATED: Words =
  client.computer === null && client.phone === null
    ? { title: 'Daedalus was updated', doing: 'Reload to go on with the new version.' }
    : { title: 'Update the app', doing: 'Your home is newer than this app.' }

/** "11:20", with the day once it is not today's. */
export function asOfText(at: number, now = new Date()): string {
  const then = new Date(at)
  const time = then.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false })
  if (then.toDateString() === now.toDateString()) return time
  return `${then.toLocaleDateString([], { day: 'numeric', month: 'short' })}, ${time}`
}

/** A start that takes this long is worth a word. */
const CONNECTING_MS = 2_500

export function ConnectionNotice() {
  return <Held>{useNotice()}</Held>
}

function useNotice(): ReactNode {
  const link = useLink()
  const own = useOwn()
  const [slow, setSlow] = useState(false)
  useEffect(() => {
    const t = setTimeout(() => setSlow(true), CONNECTING_MS)
    return () => clearTimeout(t)
  }, [])
  // Not let in is no fault of the connection: its page says what to do.
  if (client.computer !== null && own?.letIn === false) return null
  if (link.at === 'updated') return <Notice words={UPDATED} link={link} />
  if (link.at === 'away') return <Notice words={troubleWords(link.trouble)} link={link} />
  if (link.at === 'opening' && slow)
    return (
      <Notice words={{ title: 'Connecting', doing: 'This is what was last known.' }} link={link} />
    )
  return null
}

function Notice({ words, link }: { words: Words; link: ServerLink }) {
  const own = hasOwnPage
  const here = useRouterState({ select: (s) => s.location.pathname === THIS_COMPUTER })
  return (
    <div
      role="status"
      data-connection={link.trouble ?? link.at}
      className={cn(
        'sticky top-[calc(var(--inset-top)+0.5rem)] z-30 mb-6 flex flex-wrap items-center gap-x-4 gap-y-1 rounded-2xl bg-popover px-4.5 py-3.5 text-ui shadow-[0_0_0_1px_var(--rim),0_4px_14px_color-mix(in_srgb,var(--overlay)_8%,transparent)] max-rail:top-[calc(var(--inset-top)+3.5rem)]',
        UNDER_TOP,
      )}
    >
      <div className="min-w-0 flex-1 basis-56">
        <p className="m-0 text-foreground [font-weight:560]">
          {words.title}
          {link.asOf !== null && link.at !== 'updated' && (
            <span className="whitespace-nowrap text-muted-foreground [font-weight:400]">
              {' '}
              As of {asOfText(link.asOf)}
            </span>
          )}
        </p>
        <p id={WAITS_ID} className="m-0 text-muted-foreground">
          {words.doing}
          {link.at === 'away' && ' Changes wait until then.'}
        </p>
      </div>
      {link.at === 'updated' && !own && (
        <Button size="sm" onClick={() => window.location.reload()}>
          Reload
        </Button>
      )}
      {link.at === 'away' && own && !here && (
        <Button asChild size="sm" variant="outline">
          <Link to={THIS_COMPUTER}>{thisDevice()}</Link>
        </Button>
      )}
    </div>
  )
}

/** The whole window, when there is nothing of the server's to show. */
export function NothingYet({ failure }: { failure: string | null }) {
  const link = useLink()
  const removed = link.trouble === 'removed'
  const words: Words =
    failure !== null
      ? { title: 'Daedalus could not start', doing: failure }
      : link.at === 'updated'
        ? UPDATED
        : link.at === 'away'
          ? troubleWords(link.trouble)
          : { title: 'Connecting', doing: 'Looking for your home.' }
  const waiting = failure === null && link.at === 'opening'
  return (
    <main
      className="grid min-h-dvh place-items-center bg-background px-6 text-center text-foreground"
      data-start={failure !== null ? 'failed' : (link.trouble ?? link.at)}
    >
      <OwnTheme scheme="system" />
      <div className="grid max-w-[26rem] justify-items-center">
        <img src="/icon.svg" alt="" width={72} height={72} className="size-18" />
        {/* A quick start says nothing: the words come after a moment. */}
        <div
          role="status"
          className={
            waiting
              ? 'fade-in animate-in fill-mode-both delay-700 duration-300 motion-reduce:animate-none'
              : undefined
          }
        >
          <h1 className="m-0 mt-6 text-sub">{words.title}</h1>
          <p className="m-0 mt-1.5 text-balance text-state text-muted-foreground">{words.doing}</p>
          {link.at === 'away' && !removed && failure === null && client.kept !== null && (
            <p className="m-0 mt-3 text-balance text-ui text-muted-foreground">
              Nothing is kept on this phone or computer yet. Once it has connected, it also opens
              without your home.
            </p>
          )}
        </div>
        <div className="mt-8 flex min-h-11 flex-wrap justify-center gap-2">
          {removed && client.phone !== null ? (
            <Button size="lg" onClick={() => void client.phone?.unpair()}>
              Pair again
            </Button>
          ) : failure !== null || link.at === 'updated' ? (
            <Button size="lg" onClick={() => window.location.reload()}>
              Reload
            </Button>
          ) : (
            link.at === 'away' && (
              <Button size="lg" onClick={() => void look()}>
                Try now
              </Button>
            )
          )}
          {link.at === 'away' && !removed && hasOwnPage && (
            <Button asChild size="lg" variant="outline">
              <a href={THIS_COMPUTER}>{thisDevice()}</a>
            </Button>
          )}
        </div>
      </div>
    </main>
  )
}
