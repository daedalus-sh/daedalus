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

/** How long the bar says what was just done, once nothing waits any more. */
const SAID_MS = 5_000
/** The run whose end was closed, so that it does not come back on the next page. */
const CLOSED = 'daedalus:apply-closed'

const closedRun = () => {
  try {
    return localStorage.getItem(CLOSED)
  } catch {
    return null
  }
}

export function PendingApplyBar() {
  const router = useRouter()
  const [data, setData] = useState<PendingApply | null>(null)
  // What was just done, and the plan it was done with: that plan is spent, whatever it lists.
  const [said, setSaid] = useState<{ what: string; plan: PendingApply | null } | null>(null)
  const [closed, setClosed] = useState(closedRun)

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

  useEffect(() => {
    if (said === null || said.plan === data) return
    const t = setTimeout(() => setSaid(null), SAID_MS)
    return () => clearTimeout(t)
  }, [said, data])

  if (data === null) return null
  const { status, ...plan } = data
  const saying = said !== null && (said.plan === data || plan.changed.length === 0)
  return (
    <ApplyBar
      // A run another door started or ended since is drawn from its start.
      key={`${status.id ?? ''} ${status.state}`}
      plan={plan}
      said={saying ? said.what : null}
      onSaid={(what) => setSaid({ what, plan: data })}
      closed={status.id !== null && status.id === closed}
      onClose={(id) => {
        setClosed(id)
        try {
          if (id !== null) localStorage.setItem(CLOSED, id)
        } catch {
          // Without storage it comes back on the next visit, and can be closed again.
        }
      }}
      onMoved={(now) => setData({ ...now, status })}
      initialStatus={status}
    />
  )
}
