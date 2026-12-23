import { ArrowRightIcon } from 'lucide-react'
import { useEffect, useState } from 'react'
import type { ChangeLine } from '../lib/apply-words'

const SHOW = 'daedalus:show-changes'

/** Unfold the bar with what waits to be applied, and go to it. */
export function showChanges(): void {
  window.dispatchEvent(new Event(SHOW))
  document.getElementById('apply-bar')?.querySelector('button')?.focus()
}

/** What an Apply would change: one line, or the count with the lines behind it. */
export function ChangeLines({ lines }: { lines: ChangeLine[] }) {
  const [open, setOpen] = useState(false)
  useEffect(() => {
    const show = () => setOpen(true)
    window.addEventListener(SHOW, show)
    return () => window.removeEventListener(SHOW, show)
  }, [])
  const [first] = lines
  if (first === undefined) return <strong>Nothing to apply</strong>
  if (lines.length === 1) return <Line line={first} />
  return (
    <>
      <strong>{lines.length} changes</strong>
      <button
        type="button"
        aria-expanded={open}
        className="ml-2.5 cursor-pointer rounded-sm border-0 bg-transparent p-0 text-muted-foreground text-ui underline decoration-faint underline-offset-[3px] hover:text-foreground"
        onClick={() => setOpen(!open)}
      >
        {open ? 'Hide them' : 'Show them'}
      </button>
      {open && (
        <ul className="m-0 mt-2 grid max-h-[40vh] list-none gap-1.5 overflow-auto p-0">
          {lines.map((line) => (
            <li key={`${line.of} ${line.field}`}>
              <Line line={line} />
            </li>
          ))}
        </ul>
      )}
    </>
  )
}

function Line({ line: { of, field, from, to } }: { line: ChangeLine }) {
  return (
    <span className="[overflow-wrap:anywhere]">
      <strong>{of}</strong>{' '}
      <span className="text-muted-foreground">
        {field}
        {to !== undefined && ':'}
      </span>
      {to !== undefined && (
        <>
          {' '}
          <span className="text-muted-foreground">{from}</span>{' '}
          <ArrowRightIcon aria-label="to" className="inline size-3.5 align-[-2px] text-faint" />{' '}
          <span>{to}</span>
        </>
      )}
    </span>
  )
}
