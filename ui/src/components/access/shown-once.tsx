import { CheckIcon, CopyIcon } from 'lucide-react'
import { useId, useState } from 'react'
import { FIELD_LABEL, NOTE_SHOWN } from '../settings/shared'
import { Button } from '../ui/button'

// A recovery key, shown the one time the controller hands it out (wave
// 6.4.4): after a setup, a rotation or a recovery. It is not kept anywhere
// on this page or in the browser; leaving without storing it loses it, and
// the owner then makes a new one from /access.

export function ShownOnce({
  value,
  onDone,
  done = 'Continue',
}: {
  value: string
  onDone: () => void
  done?: string
}) {
  const box = useId()
  const [stored, setStored] = useState(false)
  const [copied, setCopied] = useState(false)
  const copy = () =>
    navigator.clipboard
      .writeText(value)
      .then(() => setCopied(true))
      .catch(() => setCopied(false))

  return (
    <div className="flex flex-col gap-4">
      <p className={NOTE_SHOWN}>
        Your recovery key. It is shown this once: store it in your password manager now. With it, a
        fresh browser signs you back in after losing every device, and it then works no more (you
        get the next one).
      </p>
      <div className="flex items-center gap-2 rounded-xl border border-hairline bg-surface-raised px-3.5 py-3">
        <code className="min-w-0 flex-1 select-all font-mono text-[0.85rem] [overflow-wrap:anywhere]">
          {value}
        </code>
        <Button variant="outline" size="sm" onClick={copy} aria-label="Copy the recovery key">
          {copied ? <CheckIcon aria-hidden="true" /> : <CopyIcon aria-hidden="true" />}
          {copied ? 'Copied' : 'Copy'}
        </Button>
      </div>
      <label className="flex items-center gap-2" htmlFor={box}>
        <input
          id={box}
          type="checkbox"
          checked={stored}
          onChange={(e) => setStored(e.target.checked)}
        />
        <span className={FIELD_LABEL}>I stored it in my password manager</span>
      </label>
      <Button className="w-full" disabled={!stored} onClick={onDone}>
        {done}
      </Button>
    </div>
  )
}
