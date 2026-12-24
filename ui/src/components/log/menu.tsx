import { ArrowUpRight, Check, Ellipsis, Link2, type LucideIcon } from 'lucide-react'
import { useState } from 'react'
import { cn } from '../../lib/cn'
import { copyText } from '../../lib/copy-text'
import { grafanaLogs } from '../../lib/grafana-logs'
import { type LogSource, logSearch } from '../../lib/log-source'
import { useSite } from '../../lib/site-context'
import { Button } from '../ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '../ui/dropdown-menu'
import type { Look } from './view'

/** The look as the address of the Logs page. */
export const searchOf = (source: LogSource, look: Look) => ({
  ...logSearch(source),
  range: look.range,
  ...(look.find === '' ? {} : { find: look.find }),
  ...(look.levels.length === 0 ? {} : { level: look.levels.join() }),
  ...(look.between === null ? {} : { from: look.between[0], to: look.between[1] }),
})

export function LiveToggle({ live, onLive }: { live: boolean; onLive: (live: boolean) => void }) {
  return (
    <Button variant="outline" aria-pressed={live} onClick={() => onLive(!live)}>
      <span
        aria-hidden="true"
        className={cn(
          'size-2 rounded-full',
          live ? 'bg-success motion-safe:animate-pulse' : 'shadow-[inset_0_0_0_1.5px_var(--faint)]',
        )}
      />
      Live
    </Button>
  )
}

export function LogMenu({ source, look }: { source: LogSource; look: Look }) {
  const site = useSite()
  const [copied, setCopied] = useState(false)
  const link = () => {
    const q = new URLSearchParams(
      Object.entries(searchOf(source, look)).map(([k, v]) => [k, String(v)]),
    )
    return `${window.location.origin}/logs?${q.toString()}`
  }
  const Say = ({ icon: Icon, children }: { icon: LucideIcon; children: string }) => (
    <>
      <Icon aria-hidden="true" />
      {children}
    </>
  )
  return (
    <DropdownMenu onOpenChange={() => setCopied(false)}>
      <DropdownMenuTrigger asChild>
        <Button variant="outline" size="icon" aria-label="More about this log" title="More">
          <Ellipsis />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuItem
          onSelect={(e) => {
            e.preventDefault()
            void copyText(link()).then(() => setCopied(true))
          }}
        >
          <Say icon={copied ? Check : Link2}>
            {copied ? 'Copied' : 'Copy a link to what is shown'}
          </Say>
        </DropdownMenuItem>
        <DropdownMenuItem asChild>
          <a
            href={grafanaLogs(site, source, look.find, look.range)}
            target="_blank"
            rel="noreferrer"
          >
            <Say icon={ArrowUpRight}>Open in Grafana</Say>
          </a>
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}
