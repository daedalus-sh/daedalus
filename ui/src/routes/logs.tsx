import { createFileRoute, Link } from '@tanstack/react-router'
import { ChevronRight } from 'lucide-react'
import { useState } from 'react'
import { grafanaFind, ServiceLogs } from '../components/logs'
import { OutIcon } from '../components/out-icon'
import { PlaceHead } from '../components/place-head'
import { EMPTY } from '../components/tokens'
import { Button } from '../components/ui/button'
import { Input } from '../components/ui/input'
import { Board } from '../components/viz'
import { known } from '../lib/known'
import { type LogSource, logName, logSearch, readLogSearch, sourceOf } from '../lib/log-source'
import { useSite } from '../lib/site-context'
import { fetchPaletteFn } from '../server/shell'

// Every log this server keeps, by name, and one of them open. Search leads here with a stream, with
// words to look for, or with both.

export const Route = createFileRoute('/logs')({
  validateSearch: readLogSearch,
  loader: async () => ({ logs: (await known('palette', fetchPaletteFn)).logs }),
  component: Logs,
})

function Logs() {
  const search = Route.useSearch()
  const source = sourceOf(search)
  if (source === null) return <Streams find={search.find ?? ''} />
  const name = logName(source)
  return (
    <>
      <PlaceHead page="/logs" sub={name} />
      <ServiceLogs
        key={JSON.stringify(search)}
        source={source}
        title={`${name} logs`}
        find={search.find ?? ''}
      />
    </>
  )
}

const KIND: Record<string, string> = {
  container: 'Services',
  stack: 'Several together',
  unit: 'The server’s own jobs',
  units: 'The server’s own jobs',
  job: 'Files',
}

function Streams({ find }: { find: string }) {
  const { logs } = Route.useLoaderData()
  const site = useSite()
  const [text, setText] = useState('')
  const q = text.trim().toLowerCase()
  const shown = logs.filter((s) => logName(s).toLowerCase().includes(q))
  const groups = new Map<string, LogSource[]>()
  for (const s of shown) {
    const kind = KIND[Object.keys(s)[0] ?? ''] ?? 'Files'
    groups.set(kind, [...(groups.get(kind) ?? []), s])
  }
  return (
    <>
      <PlaceHead page="/logs" />
      {find !== '' && (
        <div className="mb-7 flex flex-wrap items-center justify-between gap-3 rounded-2xl bg-raised px-4.5 py-3.5 text-ui">
          <span>
            Looking for <b className="font-semibold">“{find}”</b>. Pick a log to look in, or look in
            all of them at once.
          </span>
          <Button asChild>
            <a href={grafanaFind(site, find)} target="_blank" rel="noreferrer">
              Look in all <OutIcon />
            </a>
          </Button>
        </div>
      )}
      <Input
        type="search"
        aria-label="Find a log"
        placeholder={`Find one of ${String(logs.length)} logs`}
        className="mb-7 max-w-80 max-rail:max-w-none"
        value={text}
        onChange={(e) => setText(e.target.value)}
      />
      {shown.length === 0 && <p className={EMPTY}>No log with that name.</p>}
      <div className="flex flex-col gap-11">
        {[...groups].map(([kind, sources]) => (
          <Board key={kind} title={kind}>
            <ul className="m-0 grid list-none grid-cols-[repeat(auto-fill,minmax(15rem,1fr))] gap-x-8 p-0">
              {sources.map((s) => (
                <li key={JSON.stringify(s)} className="border-border border-t">
                  <Link
                    to="/logs"
                    search={{ ...logSearch(s), ...(find === '' ? {} : { find }) }}
                    data-row=""
                    className="flex min-h-11 items-center gap-2 text-ui font-medium text-foreground no-underline hover:underline"
                  >
                    <span className="min-w-0 flex-1 truncate" title={logName(s)}>
                      {logName(s)}
                    </span>
                    <ChevronRight className="size-4 flex-none text-faint" />
                  </Link>
                </li>
              ))}
            </ul>
          </Board>
        ))}
      </div>
    </>
  )
}
