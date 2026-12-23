import { RouterProvider } from '@tanstack/react-router'
import { useEffect, useState } from 'react'
import { client } from '../lib/client'
import { isAway } from '../lib/client/error'
import { linkNow, useLink } from '../lib/client/link'
import { errorText } from '../lib/redact'
import { follow, getRouter } from '../router'
import { NothingYet } from './connection'
import { THIS_COMPUTER } from './this-computer/frame'

type Router = ReturnType<typeof getRouter>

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
    void next.load().then(() => {
      if (!live) return
      const root = next.state.matches[0]
      if (root?.loaderData) {
        follow(next, returns)
        setFailure(null)
        setRouter(next)
      } else if (!isAway(root?.error)) setFailure(errorText(root?.error))
    })
    return () => {
      live = false
    }
  }, [router, link.ready, link.at, link.returns])

  if (router === null || removed) return <NothingYet failure={removed ? null : failure} />
  return <RouterProvider router={router} />
}
