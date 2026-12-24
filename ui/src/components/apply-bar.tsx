import { useRouter } from '@tanstack/react-router'
import { useEffect, useRef, useState } from 'react'
import type { ApplyStatus } from '../host/apply'
import type { ApplyPlan } from '../host/pending-apply'
import { changeLines } from '../lib/apply-words'
import { cn } from '../lib/cn'
import { REBOOT_REQUIRED } from '../lib/reboot-required'
import { applyRegistry, discardPending, fetchApplyStatus } from '../server/registry'
import { ARM_MS } from './armed-confirm'
import { ChangeLines } from './change-lines'
import { RebootRequired } from './reboot-required'
import { usePolledStatus } from './status'
import { Button } from './ui/button'
import { useAction } from './use-action'
import { useArmed } from './use-armed'

// The commit bar. Appears when the database no longer describes what Nix
// built, and stays until an apply reconciles them.
//
// Applying is a real system rebuild, so this is the one control in the app
// that is deliberately slow, explicit, and impossible to trigger by accident:
// it names what changed, it needs a click, and it reports the phase the host
// agent is actually in rather than a spinner.

const PHASES = new Map([
  ['waiting', 'Waiting for its turn'],
  ['validating', 'Looking over the change'],
  ['writing', 'Writing the files'],
  ['committing', 'Saving them'],
  ['building', 'Building'],
  ['switching', 'Starting what changed'],
  ['checking', 'Looking if all is well'],
  ['pushing', 'Sending a copy to GitHub'],
])

/** How long the bar keeps saying that the last Apply left something not well. */
const UNWELL_MS = 60 * 60_000

/** What the bar says of a run that failed; its note and reason follow. */
export function failedTitle({ outcome, phase }: Pick<ApplyStatus, 'outcome' | 'phase'>): string {
  switch (outcome) {
    case 'unchanged':
      return `Apply stopped at ${phase}.`
    case 'put-back':
      return `Apply failed at ${phase} and was put back.`
    case 'not-put-back':
      return `Apply failed at ${phase} and was not put back.`
    default:
      return `Nobody saw how this Apply ended. It was last at ${phase}.`
  }
}

/** Whether the last Apply worked and left something not well, not long ago. */
export function leftUnwell(
  s: Pick<ApplyStatus, 'state' | 'outcome' | 'finishedAt'>,
  now: number,
): boolean {
  return (
    s.state === 'done' &&
    s.outcome === 'unhealthy' &&
    s.finishedAt !== null &&
    now - Date.parse(s.finishedAt) < UNWELL_MS
  )
}

/** The keyboard goes on from the question it opened. */
const focus = (el: HTMLButtonElement | null) => el?.focus()

export function ApplyBar({
  plan: { changed, digest },
  onMoved,
  initialStatus,
}: {
  /** What is listed, and the digest that holds the Apply to it. */
  plan: ApplyPlan
  /** The Apply was refused because the plan moved: the one to show now. */
  onMoved: (now: ApplyPlan) => void
  initialStatus: ApplyStatus
}) {
  const router = useRouter()
  // Discard is two presses: the first arms it and says what it throws away,
  // the second does it, and it disarms itself if nobody confirms.
  const [armed, arm, disarm] = useArmed(ARM_MS)
  const discard = useAction()
  // `refusal` is why the host would not start (already running, nothing to
  // apply) — distinct from status.error, which is a run that started and
  // failed.
  const { status, running, refusal, start } = usePolledStatus({
    initial: initialStatus,
    fetch: () => fetchApplyStatus(),
    onSettle: () => {
      // Pull fresh drift + status: a successful apply clears the bar.
      void router.invalidate()
    },
  })

  // An Apply whose build needs a reboot (lib/reboot-required.ts) committed and
  // built the change but activated nothing; the bar keeps saying so until the
  // box has booted since (host/apply.ts readApplyStatus).
  const rebootPending =
    !running &&
    status.state === 'done' &&
    status.phase === REBOOT_REQUIRED &&
    status.rebootPending === true
  const unwell = !running && leftUnwell(status, Date.now())

  // The room the floating bar covers, measured: the bar wraps to two or three
  // lines on a phone, so a fixed spacer either hid the page's end under it or
  // left a gap on a desktop.
  const bar = useRef<HTMLDivElement>(null)
  const [room, setRoom] = useState(96)
  useEffect(() => {
    const el = bar.current
    if (el === null) return
    const ro = new ResizeObserver(() => setRoom(el.offsetHeight + 24))
    ro.observe(el)
    return () => ro.disconnect()
  })

  if (changed.length === 0 && !running && status.state !== 'failed' && !rebootPending && !unwell)
    return null

  // Built from the copy, the runner says `testing` where it would say `switching`. A phase this list
  // does not know is shown as it comes.
  const phase = status.phase === 'testing' ? 'switching' : status.phase
  const lines = changeLines(changed)
  const at = [...PHASES.keys()].indexOf(phase)

  return (
    <>
      {/* The room the floating bar covers, reserved only while it is shown,
          so the end of the page is never hidden under it. */}
      <div aria-hidden="true" style={{ height: room }} />
      <div
        ref={bar}
        id="apply-bar"
        className="fixed right-[calc(24px+env(safe-area-inset-right))] bottom-[calc(20px+env(safe-area-inset-bottom))] left-[calc(var(--sidebar-w)+24px)] z-20 mx-auto flex max-w-[760px] flex-wrap items-center gap-x-4 gap-y-2.5 rounded-[18px] bg-popover py-3 pr-3 pl-5 shadow-float max-rail:right-3 max-rail:bottom-[calc(88px+env(safe-area-inset-bottom))] max-rail:left-3 max-rail:pr-3 max-rail:pl-4"
      >
        <div className="min-w-0 flex-[1_1_18rem] text-ui [&_strong]:font-bold">
          {running ? (
            <>
              <strong aria-live="polite">{PHASES.get(phase) ?? (phase || 'Starting')}</strong>
              {at !== -1 && (
                <>
                  <span className="ml-2.5 text-muted-foreground">
                    Step {at + 1} of {PHASES.size}
                  </span>
                  <span aria-hidden="true" className="mt-2 mb-0.5 flex gap-1">
                    {[...PHASES.keys()].map((p, i) => (
                      <span
                        key={p}
                        className={cn(
                          'h-1 flex-1 rounded-full transition-colors duration-150',
                          i < at && 'bg-foreground',
                          i === at && 'animate-pulse bg-foreground motion-reduce:animate-none',
                          i > at && 'bg-lifted',
                        )}
                      />
                    ))}
                  </span>
                </>
              )}
            </>
          ) : status.state === 'failed' ? (
            <>
              <strong>{failedTitle(status)}</strong>{' '}
              <span className="break-words">{status.note}</span>
              <pre className="mt-1.5 mb-0 max-h-28 overflow-auto max-rail:max-h-[34vh] whitespace-pre-wrap text-note text-danger-ink">
                {status.error}
              </pre>
              {lines.length > 0 && (
                <div className="mt-1.5">
                  <ChangeLines lines={lines} />
                </div>
              )}
            </>
          ) : unwell && changed.length === 0 ? (
            <>
              <strong>The last Apply left something not well.</strong>{' '}
              <span className="break-words">{status.note}</span>
            </>
          ) : rebootPending ? (
            <>
              <strong>The last Apply takes effect at the next boot.</strong>
              <div className="mt-1.5">
                <RebootRequired note={status.error} />
              </div>
            </>
          ) : (
            <>
              <ChangeLines lines={lines} />
              {refusal !== null && <p className="m-0 mt-1 text-danger-ink">{refusal}</p>}
              {discard.error !== null && (
                <p className="m-0 mt-1 text-danger-ink">{discard.error}</p>
              )}
              {discard.notice !== null && (
                <p className="m-0 mt-1 text-muted-foreground">{discard.notice}</p>
              )}
            </>
          )}
          {armed && (
            <p className="fade-in m-0 mt-1 animate-in text-muted-foreground duration-150">
              Discarding loses {lines.length === 1 ? 'it' : 'all of them'}.
            </p>
          )}
        </div>

        <div className="ml-auto flex flex-wrap items-center justify-end gap-2 max-rail:ml-0 max-rail:w-full max-rail:[&>button]:flex-1">
          {!running && changed.length > 0 && armed && (
            <>
              <Button ref={focus} type="button" variant="ghost" onClick={disarm}>
                Cancel
              </Button>
              <Button
                type="button"
                variant="destructive"
                disabled={discard.busy}
                onClick={() => {
                  disarm()
                  discard.run(() => discardPending(), {
                    notice: ({ value: v }) =>
                      v.kept.length === 0
                        ? 'Back to what the server runs.'
                        : `Back to what the server runs, but for ${v.kept.join(', ')}: apply it, or undo it on its page.`,
                  })
                }}
              >
                Discard
              </Button>
            </>
          )}
          {!running && changed.length > 0 && !armed && (
            <Button type="button" variant="outline" disabled={discard.busy} onClick={arm}>
              {discard.busy ? 'Discarding…' : 'Discard'}
            </Button>
          )}
          {!armed && !running && (
            <Button
              type="button"
              disabled={changed.length === 0 || discard.busy}
              onClick={() => {
                start(async () => {
                  const r = await applyRegistry({ data: { digest } })
                  if (r.ok) return { ok: true, value: r.value.id }
                  if (r.pending !== undefined) onMoved(r.pending)
                  return r
                })
              }}
            >
              Apply
            </Button>
          )}
        </div>
      </div>
    </>
  )
}
