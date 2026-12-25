import { errorText } from '../lib/redact'
import { Coming } from './together'
// The error surface, at its two sizes.
//
// `ErrorPanel` is a whole page: the root route's errorComponent, reached when
// a loader or render throws with nothing nearer to catch it — the router's
// default there is a raw stack over a blank document. `AwaitError` is one
// section of a page: the streamed tabs resolve behind <Await>, and a rejected
// promise there would otherwise throw past its Suspense fallback and take the
// rest of the page with it.
//
// <Await> has no error slot in this router version (1.170.x), so
// `GuardedAwait` composes the router's CatchBoundary around it. The boundary
// resets when `resetKey` changes — which is what lets switching tabs clear a
// caught failure without a full reload.

import {
  Await,
  CatchBoundary,
  type ErrorComponentProps,
  useRouter,
  useRouterState,
} from '@tanstack/react-router'
import {
  createContext,
  type ReactNode,
  useContext,
  useEffect,
  useReducer,
  useRef,
  useState,
} from 'react'
import { client } from '../lib/client'
import { isAway } from '../lib/client/error'
import { useLink } from '../lib/client/link'
import { eraNow } from '../lib/known'
import { noteProblem } from '../lib/problems'
import { PageHead } from './page'
import { REPORT_IS, SaveReport } from './save-report'
import { Alert } from './ui/alert'
import { Button } from './ui/button'

function message(error: unknown): string {
  return errorText(error)
}

/**
 * Retry, properly: invalidate FIRST, so the loaders run again, then reset the
 * boundary. Reset alone re-renders against the same rejected loader data and
 * lands straight back in the error state.
 */
function useRetry(reset: () => void) {
  const router = useRouter()
  return () => {
    void router.invalidate().then(() => {
      reset()
    })
  }
}

/** Try again by itself when the server is back. */
function useReturn(error: unknown, retry: () => void) {
  const { returns } = useLink()
  const was = useRef(returns)
  useEffect(() => {
    if (was.current === returns) return
    was.current = returns
    if (isAway(error)) retry()
  }, [returns, error, retry])
}

export function ErrorPanel({ error, reset }: ErrorComponentProps) {
  // Kept, so a report saved later from Settings still has it.
  useEffect(() => noteProblem(error), [error])
  const retry = useRetry(reset)
  useReturn(error, retry)
  if (isAway(error))
    return (
      <PageHead sub title="Not kept on this phone or computer">
        This page opens by itself when the connection is back.
      </PageHead>
    )
  return (
    <>
      <PageHead sub title="Something broke">
        This page could not be shown. Reload it; if it breaks again, save a report and send it to
        whoever looks after Daedalus.
      </PageHead>
      <p
        data-broke=""
        className="my-4 rounded-xl bg-raised px-4 py-3 font-mono text-note text-danger-ink break-words"
      >
        {message(error)}
      </p>
      <div className="flex flex-wrap items-start gap-2">
        <Button type="button" onClick={retry}>
          Reload
        </Button>
        <SaveReport error={error} />
      </div>
      <p className="mt-3 max-w-[34rem] text-pretty text-muted-foreground text-ui">{REPORT_IS}</p>
    </>
  )
}

/**
 * Nothing lives at this address.
 *
 * Its own component rather than the router's default, for two reasons. The
 * default is a bare `<p>Not Found</p>` outside the shell's typography, and the
 * router warns on the server for every request that reaches it — which on this
 * box is every browser asking for `/favicon.ico`, so the warning was most of
 * what the log said. Not an error: there is nothing to retry and nothing to
 * report, so it offers the one useful thing, the way back.
 */
/** Whether the server has the page asked for, and this build cannot draw it. */
const isNewer = (path: string, tab: unknown, missing: readonly string[]): boolean => {
  const category = /^\/c\/([^/]+)\/?$/.exec(path)?.[1]
  return missing.some((m) =>
    typeof tab === 'string' ? m === `${category}/${tab}` : m.startsWith(`${category}/`),
  )
}

export function NotFoundPanel() {
  const newer = useRouterState({
    select: ({ location, matches }) => {
      const root = matches[0]?.loaderData as { missing?: string[] } | undefined
      return isNewer(location.pathname, location.search.tab, root?.missing ?? [])
    },
  })
  if (newer && (client.computer !== null || client.phone !== null))
    return (
      <PageHead sub title="Update the app">
        Your home has this page, and this app is too old to show it.
      </PageHead>
    )
  return (
    <>
      <PageHead sub title="Nothing here">
        There is no page at this address. It may have a new name, or the link has a mistake in it.
      </PageHead>
      <p>
        <Button asChild>
          <a href="/">Back to Home</a>
        </Button>
      </p>
    </>
  )
}

/** What stands around a failed section, when the section is the whole page. */
type Around = (failure: ReactNode) => ReactNode
const bare: Around = (failure) => failure
const AroundError = createContext(bare)

function AwaitError(props: ErrorComponentProps) {
  return useContext(AroundError)(<Failure {...props} />)
}

function Failure({ error, reset }: ErrorComponentProps) {
  const retry = useRetry(reset)
  useReturn(error, retry)
  if (isAway(error))
    return (
      <p className="m-0 rounded-2xl bg-raised px-4.5 py-3.5 text-muted-foreground text-ui">
        This part is not kept on this phone or computer. It shows when the connection is back.
      </p>
    )
  return (
    <Alert
      data-broke=""
      variant="destructive"
      className="flex flex-wrap items-center justify-between gap-x-6 gap-y-2 before:hidden"
    >
      <span>
        This section failed to load.
        <span className="block font-mono text-note text-muted-foreground break-words">
          {message(error)}
        </span>
      </span>
      <Button type="button" variant="outline" size="sm" onClick={retry}>
        Retry
      </Button>
    </Alert>
  )
}

/**
 * Drop-in for a streamed `<Await>` whose failure should cost one section —
 * and which, once it has answered, never shows its skeleton again.
 *
 * Every loader hands the page NEW promises, on purpose: the frame renders
 * the instant you click and the boards stream in behind it. The cost is
 * that a page you had already read would stream in again — the router keeps
 * its loader result for `defaultStaleTime`, but past that (or on a reload
 * it decided to run) the section gets a fresh promise, suspends, and the
 * skeleton flashes over content that was on screen a second ago. What the
 * eye expects from a native app is the opposite: what you saw last time,
 * at once, and the new answer replacing it in place if it differs.
 *
 * So a section remembers its last result, in this module, keyed by the
 * caller's `resetKey` (which every page builds from the tab and the subject)
 * plus its `slot` — the name a page gives a section when it draws several
 * behind one key. On the client, a section with a
 * memory renders it immediately and settles the new promise in an effect;
 * a section without one — the first visit, and every server render — awaits
 * the promise itself, which is what keeps SSR streaming intact and
 * the skeleton honest: it means "never loaded", not "loading again".
 *
 * The memory is per browser tab, unbounded, and never read on the server —
 * a server-side map would hand one person's page to the next.
 */
export function GuardedAwait<T>({
  resetKey,
  slot = 'main',
  promise,
  fallback,
  failed = bare,
  children,
}: {
  resetKey: string
  /** Which of the page's sections this is, when several share a key. */
  slot?: string
  promise: Promise<T>
  fallback?: ReactNode
  /** Draws the page around a failure, where the title is part of what was asked for. */
  failed?: Around
  children: (result: T) => ReactNode
}) {
  return (
    <AroundError value={failed}>
      <CatchBoundary getResetKey={() => resetKey} errorComponent={AwaitError}>
        <Settled cacheKey={`${resetKey}#${slot}`} promise={promise} fallback={fallback}>
          {children}
        </Settled>
      </CatchBoundary>
    </AroundError>
  )
}

const settled = new Map<string, { value: unknown; era: number }>()

function Settled<T>({
  cacheKey,
  promise,
  fallback,
  children,
}: {
  cacheKey: string
  promise: Promise<T>
  fallback?: ReactNode
  children: (result: T) => ReactNode
}) {
  // Whether the effect below may run at all: on the server there is no memory,
  // and on the client's first render after hydration there is none either, so
  // both go through <Await> and agree.
  // A section drawn after something was made or removed does not start from an older answer; one
  // already on screen keeps what it shows until the next.
  const here = useRef<string | null>(null)
  const kept = typeof window === 'undefined' ? undefined : settled.get(cacheKey)
  const remembered = kept !== undefined && (kept.era === eraNow() || here.current === cacheKey)
  const [, rerender] = useReducer((n: number) => n + 1, 0)
  const [failure, setFailure] = useState<{ promise: Promise<T>; error: unknown } | null>(null)

  useEffect(() => {
    if (!remembered) return
    let live = true
    promise.then(
      (value) => {
        if (!live) return
        settled.set(cacheKey, { value, era: eraNow() })
        rerender()
      },
      (error: unknown) => {
        // Without the server the last answer stays: the frame says its age.
        if (live && !isAway(error)) setFailure({ promise, error })
      },
    )
    return () => {
      live = false
    }
  }, [remembered, promise, cacheKey])

  // A refresh that failed is worth the section, as a first load that failed
  // is: stale numbers presented as current would be the worse lie.
  if (remembered && failure !== null && failure.promise === promise) throw failure.error

  // One <Await> in both cases, so the children keep their place in the
  // tree: rendering a remembered section bare would move them from inside
  // <Await> to outside it on the first refresh — a remount, which throws
  // away every input and switch state below and re-runs every effect.
  // React's `use` returns at once from a thenable already marked fulfilled,
  // which is what the memory hands it.
  return (
    <Await
      promise={remembered ? fulfilled(kept?.value as T) : promise}
      fallback={
        <>
          <Coming />
          {fallback}
        </>
      }
    >
      {(value) => {
        // Written during render, which is safe for an idempotent map write, and
        // the only place the first answer passes through.
        if (!remembered && typeof window !== 'undefined')
          settled.set(cacheKey, { value, era: eraNow() })
        here.current = cacheKey
        return children(value)
      }}
    </Await>
  )
}

/** A promise `use` will not suspend on: settled, and saying so. */
function fulfilled<T>(value: T): Promise<T> {
  const p = Promise.resolve(value) as Promise<T> & { status?: string; value?: T }
  p.status = 'fulfilled'
  p.value = value
  return p
}
