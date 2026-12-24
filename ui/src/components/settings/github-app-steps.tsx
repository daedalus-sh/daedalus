// The GitHub App's two steps that change it: registering one, and the
// Apply a registration is waiting on.

import { useRouter } from '@tanstack/react-router'
import { useEffect, useRef, useState } from 'react'
import type { GithubAppStatus } from '../../core/settings/types'
import {
  discardGithubPendingApplyFn,
  retryGithubApplyFn,
  startGithubAppFn,
} from '../../server/settings'
import { DAY_TIME, LocalTime } from '../ago'
import { SureButton } from '../sure-button'
import { Alert, AlertDescription, AlertTitle } from '../ui/alert'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { TextField } from './parts'
import { ERROR_NOTE, NOTE_SHOWN } from './shared'

type Launch = { action: string; manifest: string; state: string }

export function CreateApp({ app }: { app: GithubAppStatus }) {
  const [name, setName] = useState(app.defaultName)
  const { run, busy, error } = useAction()
  const [launch, setLaunch] = useState<Launch | null>(null)
  const launcher = useRef<HTMLFormElement>(null)

  // GitHub reads the manifest from a form body and answers with its own
  // confirmation page, so this has to be a top-level POST, not a fetch.
  useEffect(() => {
    if (launch !== null) launcher.current?.submit()
  }, [launch])

  // Back from GitHub without confirming: a page restored from the bfcache
  // still holds the launch, and with it a disabled button.
  useEffect(() => {
    const reset = (e: PageTransitionEvent) => {
      if (e.persisted) setLaunch(null)
    }
    window.addEventListener('pageshow', reset)
    return () => {
      window.removeEventListener('pageshow', reset)
    }
  }, [])

  const trimmed = name.trim()
  const tooLong = [...trimmed].length > app.nameMax
  const canCreate = !busy && launch === null && trimmed !== '' && !tooLong

  const create = () => {
    if (!canCreate) return
    run(() => startGithubAppFn({ data: { name: trimmed } }), {
      invalidate: false,
      onDone: (r) => {
        setLaunch(r.value)
      },
    })
  }

  return (
    <div className="mb-6 flex flex-col gap-4">
      <p className="m-0 text-ui text-muted-foreground">
        This home makes an App of its own under {app.owner}. GitHub shows what it may do and sends
        you back here. Its keys go from GitHub to the server and are sealed there; this page never
        has them.
      </p>
      <form
        className="flex flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault()
          create()
        }}
      >
        <TextField
          label="Name on GitHub"
          hint={`Nobody else on GitHub may have it. ${String(app.nameMax)} letters at most`}
          value={name}
          maxLength={app.nameMax}
          autoComplete="off"
          aria-invalid={tooLong}
          onValue={setName}
        />
        <Button type="submit" className="self-start" disabled={!canCreate}>
          {busy || launch !== null ? 'Opening GitHub…' : 'Make it on GitHub'}
        </Button>
      </form>
      {error !== null && (
        <p role="alert" className={ERROR_NOTE}>
          {error}
        </p>
      )}
      {launch !== null && (
        <form ref={launcher} method="post" action={launch.action} className="hidden">
          <input type="hidden" name="manifest" defaultValue={launch.manifest} />
          <input type="hidden" name="state" defaultValue={launch.state} />
        </form>
      )}
    </div>
  )
}

export function PendingApply({
  pending,
  owner,
  appsUrl,
}: {
  pending: NonNullable<GithubAppStatus['pending']>
  owner: string
  appsUrl: string
}) {
  const router = useRouter()
  const { run, busy, error, notice } = useAction()
  const [doing, setDoing] = useState<'retry' | 'discard'>('retry')
  const [discarded, setDiscarded] = useState<string | null>(null)

  const discard = () => {
    setDoing('discard')
    run(() => discardGithubPendingApplyFn(), {
      invalidate: false,
      onDone: (r) => {
        setDiscarded(r.value.slug)
      },
    })
  }

  // Held on screen rather than refreshed away: the tab would redraw as if
  // nothing had happened, while the one step left is on GitHub.
  if (discarded !== null) {
    return (
      <Alert className="mb-5">
        <AlertTitle>Thrown away: {discarded}</AlertTitle>
        <AlertDescription>
          <p className="m-0">
            The server forgot its keys, so it cannot use this App any more. It may still be on
            GitHub: delete it from{' '}
            <a
              href={appsUrl}
              target="_blank"
              rel="noreferrer"
              className="underline underline-offset-2"
            >
              the GitHub Apps of {owner}
            </a>{' '}
            if nothing else uses it, or its name stays taken.
          </p>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => {
              void router.invalidate()
            }}
          >
            Close
          </Button>
        </AlertDescription>
      </Alert>
    )
  }

  const retry = () => {
    setDoing('retry')
    run(() => retryGithubApplyFn(), {
      notice: 'It is being applied. Install the App once that is done.',
    })
  }

  return (
    <Alert variant="warning" className="mb-5">
      <AlertTitle>{pending.slug} is on GitHub, but not applied here</AlertTitle>
      <AlertDescription>
        <p className="m-0">{pending.reason}</p>
        <p className="m-0">
          Its keys are kept here, sealed, since <LocalTime at={pending.at} opts={DAY_TIME} />. Try
          again once nothing else waits for Apply, or throw them away if this is not the App to
          keep.
        </p>
        <div className="flex flex-wrap items-center gap-3 pt-1">
          <Button type="button" variant="outline" size="sm" disabled={busy} onClick={retry}>
            {busy && doing === 'retry' ? 'Applying…' : 'Try again'}
          </Button>
          <SureButton
            label="Throw away"
            working={doing === 'discard' ? 'Throwing away…' : 'Throw away'}
            busy={busy}
            onSure={discard}
          />
          {(error ?? notice) !== null && (
            <span className={error !== null ? ERROR_NOTE : NOTE_SHOWN}>{error ?? notice}</span>
          )}
        </div>
      </AlertDescription>
    </Alert>
  )
}
