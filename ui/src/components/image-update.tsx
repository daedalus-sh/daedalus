import { useRouter } from '@tanstack/react-router'
import { useState } from 'react'
import type { ImageUpdateStatus } from '../host/update-status'
import { cn } from '../lib/cn'
import { ceremonyArmed, ceremonyFor } from '../lib/image-ceremony'
import { fetchImageUpdateStatus, requestImageUpdateFn } from '../server/updates'
import { TypedConfirm } from './armed-confirm'
import { usePolledStatus } from './status'
import { MONO } from './tokens'
import { Button } from './ui/button'
import { Picker } from './ui/picker'
import { ranSays, Steps, Wrote } from './updates/run'

// The control that moves a pin.
//
// One component, two homes: a row of the Updates table, and — beside the
// changelog it belongs to — a service tab. Shared rather than written twice
// because the interesting part is not the button, it is everything that has to
// be true before the button is allowed to mean anything, and none of that
// should be decided per page.
//
// ── the phases are the point ──────────────────────────────────────────────
//
// This is a system rebuild, so it is deliberately slow, explicit and
// impossible to trigger by accident. It names the tag it is moving to, it
// names every OTHER container that moves with it, and while it runs it reports
// the phase the host agent is actually in rather than spinning. The vocabulary
// lives in nix/stacks/daedalus/host/image-update.sh; a phase this list has not heard of still
// renders as progress rather than blanking the tracker.

const NOTE = 'm-0 text-note text-muted-foreground'

/* The confirmation gate, drawn as a warning rather than as a form: its job is
   to interrupt, and the blast radius sentence above the input is the reason it
   exists — the typing is only what makes the interruption deliberate. */
const CEREMONY = 'w-full rounded-2xl bg-raised px-4.5 py-3.5'

/** Everything the control needs, and nothing a caller cannot already answer. */
type UpdateTarget = {
  container: string
  /** The tag running now. */
  tag: string
  /** Where it would go by default. Null = nowhere to go. */
  target: string | null
  /** Same-shape tags, newest first. Empty for a channel pin. */
  candidates: string[]
  updatable: boolean
  lockstep: string[]
  /** What else this takes down. Non-null demands the name be typed. */
  ceremony: string | null
  /** The same, owed only by a move to a new major. */
  majorCeremony?: string | null
}

export function UpdateControl({
  target: t,
  initialStatus,
}: {
  target: UpdateTarget
  initialStatus: ImageUpdateStatus
}) {
  const router = useRouter()
  // A run that ended long ago is not told again; one asked for here is, until it is closed.
  const [here, setHere] = useState(false)
  const [chosen, setChosen] = useState<string | null>(null)
  const [typed, setTyped] = useState('')

  const { status, running, refusal, start } = usePolledStatus({
    initial: initialStatus,
    fetch: () => fetchImageUpdateStatus(),
    onSettle: () => {
      // A finished update changed the pin, which changes every row on the
      // page — and on failure changed nothing, which is equally worth
      // re-reading rather than leaving a stale verdict on screen.
      void router.invalidate()
    },
  })

  // Only a run whose ONE target is this container is ours to narrate. Another
  // update in flight still disables the button (one rebuild at a time,
  // enforced on the host), but its phases belong to its own row.
  const mine =
    status.id !== null && status.targets.length === 1 && status.targets[0] === t.container

  if (!t.updatable) {
    return (
      <p className={NOTE}>
        This one is moved by hand: the new version needs more than a new number.
      </p>
    )
  }

  const to = chosen ?? t.target
  const nothingToDo = to === null
  // A channel pin moves to the tag it is already on: the digest is the change,
  // so "update to latest" is right and "update to a newer tag" is not.
  const sameTag = to === t.tag
  // Per move, not per pin: a new major can owe a ceremony its re-pull does not.
  const ceremony = ceremonyFor(t, to)
  const armed = ceremonyArmed(t.container, ceremony, typed)

  if (running && (mine || here)) {
    // Until the run writes its first word, the answer is still the one before.
    const shown =
      status.state === 'running'
        ? status
        : { ...status, state: 'running' as const, phase: '', moves: [] }
    return <UpdateProgress status={shown} />
  }

  if (mine && here && refusal === null && status.state !== 'idle') {
    const { title, says } = ranSays(status, t.container, false)
    return (
      <div aria-live="polite" className="flex flex-col items-start gap-2">
        <strong className="text-ui">{title}</strong>
        <p className={NOTE}>{says}</p>
        <Moves status={status} />
        <Wrote status={status} />
        <Button type="button" variant="outline" size="sm" onClick={() => setHere(false)}>
          Close
        </Button>
      </div>
    )
  }

  if (nothingToDo) return <p className={NOTE}>Nothing newer is out.</p>

  return (
    <div className="flex flex-col items-start gap-2.5">
      {/* The chain, stated before the button rather than after: a lockstep
          group moves containers the operator did not pick, and finding that
          out from a commit message afterwards is not consent. */}
      {t.lockstep.length > 0 && (
        <p className={NOTE}>
          Moves with it: <span className={MONO}>{t.lockstep.join(', ')}</span>. They are one
          release.
        </p>
      )}

      {t.candidates.length > 1 && (
        <span className={cn(NOTE, 'flex items-center gap-2')}>
          <span>Version</span>
          <Picker
            aria-label="Version"
            mono
            look="chip"
            value={to ?? ''}
            onChange={setChosen}
            options={t.candidates.map((c) => ({
              value: c,
              label: `${c}${c === t.target ? ', the newest' : ''}${c === t.tag ? ', as it is now' : ''}`,
            }))}
          />
        </span>
      )}

      {ceremony !== null && (
        <div className={CEREMONY}>
          <p className="mt-0 mb-2 text-note text-foreground">
            <strong>{t.container}</strong> {ceremony}.
          </p>
          <TypedConfirm name={t.container} value={typed} onChange={setTyped} />
        </div>
      )}

      {refusal !== null && (
        <p role="alert" className="m-0 text-ui text-danger-ink">
          {refusal}
        </p>
      )}

      <div className="flex flex-wrap items-center gap-2">
        <Button
          type="button"
          size="sm"
          disabled={running || !armed}
          onClick={() => {
            setHere(true)
            start(async () => {
              const r = await requestImageUpdateFn({
                data: {
                  targets: [
                    {
                      container: t.container,
                      // Omitted for a same-tag move, so the host re-resolves
                      // the tag it is on rather than being told one it knows.
                      ...(sameTag || to === null ? {} : { toTag: to }),
                    },
                  ],
                  confirm: [typed],
                  reviewed: [],
                },
              })
              // The outcome's `code` is for the MCP tool's caller; a person reads the sentence.
              return r.ok ? { ok: true, value: r.id } : { ok: false, reason: r.reason }
            })
          }}
        >
          {running ? 'Updating…' : sameTag ? `Fetch ${t.tag} again` : `Update to ${to ?? ''}`}
        </Button>
      </div>
    </div>
  )
}

/** How far a run is. */
function UpdateProgress({ status }: { status: ImageUpdateStatus }) {
  return (
    <div>
      <Steps status={status} />
      <Moves status={status} />
    </div>
  )
}

/**
 * What the host resolved this run to actually be.
 *
 * Worth showing even when it matches what the button offered: for a lockstep
 * group it is the only place the members' own tags appear, and a member marked
 * unchanged is the honest report that it was already there rather than a
 * container quietly dropped from the commit.
 */
function Moves({ status }: { status: ImageUpdateStatus }) {
  if (status.moves.length === 0) return null

  return (
    <ul className="m-0 mt-2 flex list-none flex-col gap-1 p-0 text-note">
      {status.moves.map((m) => (
        <li key={m.container} className={cn('flex gap-2.5', !m.changed && 'text-muted-foreground')}>
          <span className="min-w-[11rem] text-foreground">{m.container}</span>
          <span className={MONO}>
            {m.fromTag}
            {m.changed ? ` → ${m.toTag}` : ', as it was'}
          </span>
        </li>
      ))}
    </ul>
  )
}
