import { CheckIcon, CopyIcon } from 'lucide-react'
import { useId, useState } from 'react'
import { copyText } from '../../lib/copy-text'
import { Button } from '../ui/button'

// A recovery key, shown the one time the controller hands it out: a new one, or after a
// recovery. It is kept nowhere on this page or in the browser; leaving without storing it loses it,
// and the owner then makes another in Settings.

export function ShownOnce({
  value,
  onDone,
  done = 'Go in',
}: {
  value: string
  onDone: () => void
  done?: string
}) {
  const box = useId()
  const [stored, setStored] = useState(false)
  const [copied, setCopied] = useState(false)
  const copy = () =>
    copyText(value)
      .then(() => setCopied(true))
      .catch(() => setCopied(false))

  return (
    <div className="flex flex-col gap-5 text-left">
      <p className="m-0 text-body text-muted-foreground">
        It is shown this once. Keep it in your password manager. If you lose every phone and
        computer, it lets you back in one time, and gives you the next one. If someone else gets
        hold of your home, your other computers believe this key and not them.
      </p>
      <div className="flex items-center gap-3 rounded-[14px] bg-raised py-3 pr-3 pl-4">
        <code className="min-w-0 flex-1 select-all font-mono text-ui leading-6 [overflow-wrap:anywhere]">
          {value}
        </code>
        <Button variant="outline" size="sm" onClick={copy} aria-label="Copy the recovery key">
          {copied ? <CheckIcon aria-hidden="true" /> : <CopyIcon aria-hidden="true" />}
          {copied ? 'Copied' : 'Copy'}
        </Button>
      </div>
      <label
        className="flex min-h-9 cursor-pointer items-center gap-2.5 text-ui font-medium"
        htmlFor={box}
      >
        <input
          id={box}
          type="checkbox"
          className="size-4 accent-foreground"
          checked={stored}
          onChange={(e) => setStored(e.target.checked)}
        />
        I stored it in my password manager
      </label>
      <Button size="lg" className="w-full" disabled={!stored} onClick={onDone}>
        {done}
      </Button>
    </div>
  )
}
