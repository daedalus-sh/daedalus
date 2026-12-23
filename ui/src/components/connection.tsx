import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { client } from '../lib/client'
import { thisDevice } from '../lib/client/device'
import { type Link, useLink } from '../lib/client/link'
import type { Trouble } from '../lib/client/types'
import { WAITS_ID } from '../lib/client/waits'
import { look } from '../lib/operation'
import { OwnTheme, THIS_COMPUTER } from './this-computer/frame'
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
    case 'removed':
      return {
        title: `${thisDevice()} was removed`,
        doing: 'The server no longer lets it in, and what it kept here is gone.',
      }
    default:
      return {
        title: 'The server does not answer',
        doing: 'It may be off or restarting. Daedalus keeps trying.',
      }
  }
}

const UPDATED: Words =
  client.computer === null && client.phone === null
    ? { title: 'Daedalus was updated', doing: 'Reload to go on with the new version.' }
    : { title: 'Update the app', doing: 'The server is newer than this app.' }

/** "11:20", with the day once it is not today's. */
export function asOfText(at: number, now = new Date()): string {
  const then = new Date(at)
  const time = then.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
  if (then.toDateString() === now.toDateString()) return time
  return `${then.toLocaleDateString([], { day: 'numeric', month: 'short' })}, ${time}`
}

/** A start that takes this long is worth a word. */
const CONNECTING_MS = 2_500

export function ConnectionNotice() {
  const link = useLink()
  const [slow, setSlow] = useState(false)
  useEffect(() => {
    const t = setTimeout(() => setSlow(true), CONNECTING_MS)
    return () => clearTimeout(t)
  }, [])
  if (link.at === 'updated') return <Notice words={UPDATED} link={link} />
  if (link.at === 'away') return <Notice words={troubleWords(link.trouble)} link={link} />
  if (link.at === 'opening' && slow)
    return (
      <Notice words={{ title: 'Connecting', doing: 'This is what was last known.' }} link={link} />
    )
  return null
}

function Notice({ words, link }: { words: Words; link: Link }) {
  const box = useRef<HTMLDivElement>(null)
  // It comes and goes above what is being read, which must not move.
  useLayoutEffect(() => {
    const el = box.current
    if (el === null || window.scrollY === 0) return
    const height = el.offsetHeight + Number.parseFloat(getComputedStyle(el).marginBottom)
    window.scrollBy({ top: height, behavior: 'instant' })
    return () => {
      if (window.scrollY > 0) window.scrollBy({ top: -height, behavior: 'instant' })
    }
  }, [])
  const own = client.computer !== null || client.phone !== null
  return (
    <div
      ref={box}
      role="status"
      data-connection={link.trouble ?? link.at}
      className="sticky top-[calc(env(safe-area-inset-top)+0.5rem)] z-30 mb-6 flex flex-wrap items-center gap-x-4 gap-y-1 rounded-2xl border border-hairline bg-popover px-4 py-3 text-sm max-rail:top-[calc(env(safe-area-inset-top)+3.5rem)]"
    >
      <div className="min-w-0 flex-1 basis-56">
        <p className="m-0 text-foreground [font-weight:560]">
          {words.title}
          {link.asOf !== null && link.at !== 'updated' && (
            <span className="text-muted-foreground [font-weight:400]">
              {' '}
              · As of {asOfText(link.asOf)}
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
      {link.at === 'away' && own && (
        <Button asChild size="sm" variant="outline">
          <a href={THIS_COMPUTER}>{thisDevice()}</a>
        </Button>
      )}
    </div>
  )
}

/** The whole window, when there is nothing of the server's to show. */
export function NothingYet({ failure }: { failure: string | null }) {
  const link = useLink()
  const own = client.computer !== null || client.phone !== null
  const removed = link.trouble === 'removed'
  const words: Words =
    failure !== null
      ? { title: 'Daedalus could not start', doing: failure }
      : link.at === 'updated'
        ? UPDATED
        : link.at === 'away'
          ? troubleWords(link.trouble)
          : { title: 'Connecting', doing: 'Looking for your server.' }
  const waiting = failure === null && link.at === 'opening'
  return (
    <main
      className="grid min-h-dvh place-items-center bg-background px-6 text-center text-foreground"
      data-start={failure !== null ? 'failed' : (link.trouble ?? link.at)}
    >
      <OwnTheme scheme="system" />
      <div className="grid max-w-[26rem] justify-items-center gap-3">
        <img src="/icon.svg" alt="" className="size-14" />
        {/* A quick start says nothing: the words come after a moment. */}
        <div
          role="status"
          className={
            waiting
              ? 'fade-in animate-in fill-mode-both delay-700 duration-300 motion-reduce:animate-none'
              : undefined
          }
        >
          <h1 className="m-0 mt-2 text-xl [font-weight:620]">{words.title}</h1>
          <p className="m-0 mt-1 text-muted-foreground">{words.doing}</p>
          {link.at === 'away' && !removed && failure === null && client.kept !== null && (
            <p className="m-0 mt-3 text-muted-foreground text-sm">
              Nothing is kept on this device yet. Once it has connected, it also opens without the
              server.
            </p>
          )}
        </div>
        <div className="mt-3 flex min-h-10 flex-wrap justify-center gap-2">
          {removed && client.phone !== null ? (
            <Button onClick={() => void client.phone?.unpair()}>Pair again</Button>
          ) : failure !== null || link.at === 'updated' ? (
            <Button onClick={() => window.location.reload()}>Reload</Button>
          ) : (
            link.at === 'away' && <Button onClick={() => void look()}>Try now</Button>
          )}
          {link.at === 'away' && !removed && own && (
            <Button asChild variant="outline">
              <a href={THIS_COMPUTER}>{thisDevice()}</a>
            </Button>
          )}
        </div>
      </div>
    </main>
  )
}
