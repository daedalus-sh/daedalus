import { cancelBuildFn, retryReportFn } from '../../server/builds'
import { SureButton } from '../sure-button'
import { Button } from '../ui/button'
import { useAction } from '../use-action'

// The build page's two buttons that ask the box for something: stop this
// build, and send its failed GitHub report again. Both reload the page's
// loader afterwards so what they changed shows.

/** Stop this build: minutes of work, beside "Build again", so it asks first. */
export function CancelBuildButton({ app, id }: { app: string; id: string }) {
  const { run, busy, error } = useAction()
  return (
    <span className="inline-flex flex-wrap items-center justify-end gap-2.5 text-note">
      {error !== null && (
        <span role="alert" className="max-w-[28rem] text-right text-danger-ink">
          {error}
        </span>
      )}
      <SureButton
        label="Stop"
        working="Stopping…"
        ask="The build ends here and nothing goes live."
        variant="outline"
        size="default"
        busy={busy}
        onSure={() => run(() => cancelBuildFn({ data: { app, id } }))}
      />
    </span>
  )
}

/** Send a failed GitHub report again now; the page reloads to show what GitHub said. */
export function RetryReportButton({ app, id }: { app: string; id: string }) {
  const { run: act, busy, error } = useAction()

  const run = () => {
    act(() => retryReportFn({ data: { app, id } }))
  }

  return (
    <span className="mt-2 inline-flex flex-wrap items-center gap-2.5 text-note">
      <Button type="button" variant="outline" size="sm" disabled={busy} onClick={run}>
        {busy ? 'Sending…' : 'Tell GitHub again'}
      </Button>
      {error !== null && (
        <span role="alert" className="text-danger-ink">
          {error}
        </span>
      )}
    </span>
  )
}
