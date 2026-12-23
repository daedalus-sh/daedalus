import { RouterProvider } from '@tanstack/react-router'
import { useEffect, useState } from 'react'
import { client } from '../lib/client'
import { isAway } from '../lib/client/error'
import { linkNow, useLink } from '../lib/client/link'
import { errorText } from '../lib/redact'
import { follow, getRouter } from '../router'
import { NothingYet } from './connection'
import { readTheRest } from './later'
import { THIS_COMPUTER } from './this-computer/frame'

type Router = ReturnType<typeof getRouter>

/** An answer this quick comes with the page, not after its skeleton. */
const SOON_MS = 80
/** The first page is up and settled by then. */
const REST_MS = 1_000

/**
 * Give the parts a page draws later a moment to be there first: once React has
 * shown a skeleton, it leaves it up for 300 ms.
 */
async function soon(router: Router) {
  const parts = router.state.matches.flatMap((m) =>
    Object.values((m.loaderData as object | undefined) ?? {}).filter((v) => v instanceof Promise),
  )
  await Promise.race([
    Promise.allSettled(
      // React draws a promise that says it is settled without waiting for it.
      parts.map((p) => p.then((value) => Object.assign(p, { status: 'fulfilled', value }))),
    ),
    new Promise((done) => setTimeout(done, SOON_MS)),
  ])
}

/**
 * The app from its first moment: the pages as soon as there is anything to draw
 * them from (the server's answer, or what the app kept), and until then the one
 * page that says why not.
 */
export function Start() {
  const link = useLink()
  const [router, setRouter] = useState<Router | null>(null)
  const [failure, setFailure] = useState<string | null>(null)
  const removed = link.trouble === 'removed'

  useEffect(() => {
    if (link.at === 'signed-out') window.location.replace('/access/sign-in')
    // The desktop app joins from its own page.
    if (removed && client.computer !== null) window.location.replace(THIS_COMPUTER)
  }, [link.at, removed])

  // Tried again at every change of the link: what failed for want of the server may not now.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `at` and `returns` are that change
  useEffect(() => {
    if (router !== null || !link.ready) return
    let live = true
    const { returns } = linkNow()
    const next = getRouter()
    void next.load().then(async () => {
      await soon(next)
      if (!live) return
      const root = next.state.matches[0]
      if (root?.loaderData) {
        follow(next, returns)
        setFailure(null)
        setRouter(next)
        setTimeout(() => void readTheRest(), REST_MS)
      } else if (!isAway(root?.error)) setFailure(errorText(root?.error))
    })
    return () => {
      live = false
    }
  }, [router, link.ready, link.at, link.returns])

  if (router === null || removed) return <NothingYet failure={removed ? null : failure} />
  return <RouterProvider router={router} />
}
