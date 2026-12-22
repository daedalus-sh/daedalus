import { useRouter } from '@tanstack/react-router'
import { useEffect, useState } from 'react'
import type { PendingApply } from '../host/pending-apply'
import { fetchPendingApply } from '../server/registry'
import { ApplyBar } from './apply-bar'

// The Apply bar, one for every page.
//
// Edits are made from many places — an app's page, Settings, a service's cog
// on any module page, a game server's roster — and an edit whose Apply button
// lives on another page is an edit that looks like it did nothing. An Apply
// carries all of them at once, so the root layout draws the one bar, fed by
// the whole of what the next Apply would do (host/pending-apply.ts) and the
// digest that holds the button to exactly that.
//
// Fetched on the client, after the page, and again whenever the router
// resolves — every navigation, and every `router.invalidate()`, which is what
// each edit control calls after saving.

export function PendingApplyBar() {
  const router = useRouter()
  const [data, setData] = useState<PendingApply | null>(null)

  useEffect(() => {
    let live = true
    let soon: ReturnType<typeof setTimeout> | undefined
    const load = () => {
      fetchPendingApply()
        .then((d) => {
          if (live) setData(d)
        })
        // A bar that could not be read is no bar; the page is not its to break.
        .catch(() => undefined)
    }
    // One load of a page resolves two or three times over, the mount beside
    // them: one ask for the lot.
    const ask = () => {
      clearTimeout(soon)
      soon = setTimeout(load, 50)
    }
    ask()
    const unsubscribe = router.subscribe('onResolved', ask)
    return () => {
      live = false
      clearTimeout(soon)
      unsubscribe()
    }
  }, [router])

  if (data === null) return null
  const { status, ...plan } = data
  return (
    <ApplyBar
      // A run another door started or ended since is drawn from its start.
      key={`${status.id ?? ''} ${status.state}`}
      plan={plan}
      onMoved={(now) => setData({ ...now, status })}
      initialStatus={status}
    />
  )
}
