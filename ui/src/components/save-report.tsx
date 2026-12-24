import { useState } from 'react'
import { cn } from '../lib/cn'
import { errorText } from '../lib/redact'
import { saveReport } from '../lib/report'
import { Button } from './ui/button'

/** What a report is, for the line beside its button. */
export const REPORT_IS =
  'One file with the logs, the versions and what went wrong. Keys and passwords are left out. It goes nowhere until you send it.'

/** The button, and where the file went, under it: at its `end` where a row of settings has it. It asks nothing of the page around it, which may be broken. */
export function SaveReport({ error, end = false }: { error?: unknown; end?: boolean }) {
  const [busy, setBusy] = useState(false)
  const [said, setSaid] = useState<string | null>(null)
  const save = async () => {
    setBusy(true)
    setSaid(null)
    try {
      setSaid(await saveReport(error))
    } catch (e) {
      setSaid(`Not saved: ${errorText(e)}`)
    } finally {
      setBusy(false)
    }
  }
  return (
    <span
      className={cn(
        'inline-flex max-w-[17rem] flex-col gap-1.5',
        end ? 'items-end text-right' : 'items-start',
      )}
    >
      <Button
        type="button"
        size={end ? 'sm' : 'default'}
        variant="outline"
        disabled={busy}
        onClick={() => void save()}
      >
        {busy ? 'Saving…' : 'Save a report'}
      </Button>
      <span role="status" className="text-muted-foreground text-ui empty:hidden">
        {said}
      </span>
    </span>
  )
}
