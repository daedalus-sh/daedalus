import { CheckIcon, CopyIcon } from 'lucide-react'
import { type ReactNode, useEffect, useRef, useState } from 'react'

import { type InstallOs, installLines, pairLines } from '../../../lib/agent/install'
import { cn } from '../../../lib/cn'
import type { ControllerView } from '../../../lib/dashboard/machines'
import { MONO } from '../../settings/shared'
import { SEGMENT_ITEM, SEGMENT_ITEM_ON, SEGMENT_TRACK } from '../../tokens'
import { Button } from '../../ui/button'
import { Wrong } from '../kit'

// How a computer joins: one line per system, carrying the server's address and the fingerprint of its
// key, so the computer trusts that key from its first connection. The line runs as root, so it is
// always shown, not only copied. Below it, for one installed without a key: the key, and the line.

function CopyLine({ command, label }: { command: string; label: string }) {
  const [copied, setCopied] = useState(false)
  const line = useRef<HTMLParagraphElement>(null)
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined)
  useEffect(() => () => clearTimeout(timer.current), [])
  const copy = async () => {
    clearTimeout(timer.current)
    try {
      await navigator.clipboard.writeText(command)
      setCopied(true)
      timer.current = setTimeout(() => setCopied(false), 2000)
    } catch {
      // No clipboard (an insecure origin, a refused permission): select the
      // line so a keyboard copy takes it.
      const el = line.current
      const selection = window.getSelection()
      if (el !== null && selection !== null) {
        const range = document.createRange()
        range.selectNodeContents(el)
        selection.removeAllRanges()
        selection.addRange(range)
      }
    }
  }
  return (
    <div className="flex flex-col gap-2 sm:flex-row sm:items-start">
      <p
        ref={line}
        className={cn(
          MONO,
          'm-0 min-w-0 flex-1 select-all whitespace-pre-wrap rounded-lg bg-raised px-3 py-1.5 [overflow-wrap:anywhere]',
        )}
      >
        {command}
      </p>
      <Button
        size="sm"
        variant="outline"
        className="max-sm:w-full"
        onClick={() => void copy()}
        aria-label={`Copy the ${label}`}
      >
        {copied ? <CheckIcon /> : <CopyIcon />}
        {copied ? 'Copied' : 'Copy'}
      </Button>
    </div>
  )
}

const Step = ({ n, name, children }: { n: number; name: string; children: ReactNode }) => (
  <li className="grid grid-cols-[1.75rem_minmax(0,1fr)] gap-y-2">
    <span className="text-body text-muted-foreground tabular-nums">{n}</span>
    <span className="text-body font-semibold">{name}</span>
    <div className="col-start-2 min-w-0">{children}</div>
  </li>
)

export function Install({ controller }: { controller: ControllerView }) {
  const pinned =
    controller.reachable && controller.address !== null
      ? { address: controller.address, fingerprint: controller.fingerprint }
      : null
  const lines = installLines(pinned)
  const pair = pairLines(pinned)
  const [os, setOs] = useState<InstallOs>(lines[0]?.os ?? 'windows')
  const line = lines.find((l) => l.os === os) ?? lines[0]
  const pairLine = pair.find((l) => l.os === os)
  return (
    <div className="flex flex-col gap-5">
      <fieldset className={cn(SEGMENT_TRACK, 'm-0 mt-3 min-w-0 self-start')} aria-label="System">
        {lines.map((l) => (
          <button
            key={l.os}
            type="button"
            aria-pressed={l.os === os}
            onClick={() => setOs(l.os)}
            className={cn(SEGMENT_ITEM, 'min-w-20 justify-center', l.os === os && SEGMENT_ITEM_ON)}
          >
            {l.label}
          </button>
        ))}
      </fieldset>
      {pinned === null && (
        <Wrong>
          The server does not say where devices reach it
          {controller.reachable ? '' : ` (${controller.error})`}, so a computer cannot join now.
        </Wrong>
      )}
      {line !== undefined && pinned !== null && (
        <ol className="m-0 flex list-none flex-col gap-5 p-0">
          <Step n={1} name={`Run this in ${line.where}`}>
            <CopyLine command={line.command} label={`${line.label} install command`} />
          </Step>
          <Step n={2} name="Compare the six digits">
            <p className="m-0 text-ui text-muted-foreground">
              It appears here with the same digits it shows. Approve it, and it is in.
            </p>
          </Step>
        </ol>
      )}
      {pinned !== null && (
        <details className="text-ui text-muted-foreground">
          <summary className="cursor-pointer py-1 text-foreground max-rail:min-h-11 max-rail:py-3">
            Daedalus is installed there already
          </summary>
          <div className="mt-2 flex flex-col gap-3">
            <p className="m-0">Open it and paste the server’s key:</p>
            <CopyLine command={pinned.fingerprint} label="server’s key" />
            {pairLine !== undefined && (
              <>
                <p className="m-0">Or run this in {pairLine.where}:</p>
                <CopyLine command={pairLine.command} label={`${pairLine.label} join command`} />
              </>
            )}
            <p className="m-0">
              Running the first line again on a computer that is in already repairs it: it keeps its
              key.
            </p>
          </div>
        </details>
      )}
    </div>
  )
}
