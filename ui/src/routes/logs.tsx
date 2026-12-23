import { createFileRoute } from '@tanstack/react-router'
import { useMemo, useState } from 'react'
import { LiveToggle, LogMenu, searchOf } from '../components/log/menu'
import { LogView, type Look } from '../components/log/view'
import { useWho } from '../components/log/who'
import { ServerPage } from '../components/parts'
import { MadeOf } from '../components/server/made-of'
import { useRuns } from '../components/server/reads'
import { Picker, type PickerGroup } from '../components/ui/picker'
import { known } from '../lib/known'
import { LEVEL_PICKS } from '../lib/log-lines'
import { type LogSource, logSearch, readLogSearch, type Stream, sourceOf } from '../lib/log-source'
import { fetchPaletteFn } from '../server/shell'

// Every line the server keeps: of the whole home, or of one of its logs. What is looked at is in the
// address, so a search is a link.

export const Route = createFileRoute('/logs')({
  validateSearch: readLogSearch,
  // Without the list of them the page still reads: it only offers fewer to choose from.
  loader: async () => ({
    logs: await known('palette', fetchPaletteFn).then(
      (p) => p.logs,
      () => [],
    ),
  }),
  component: Logs,
})

const HOME = JSON.stringify({ home: true })

function Logs() {
  const search = Route.useSearch()
  const navigate = Route.useNavigate()
  const [live, setLive] = useState(false)
  const [said, setSaid] = useState('')
  const one = JSON.stringify(sourceOf(search) ?? { home: true })
  const source = useMemo(() => JSON.parse(one) as LogSource, [one])
  const who = useWho()
  const look: Look = {
    // Words are looked for further back, and one log is quieter than all of them.
    range: search.range ?? (one === HOME && search.find === undefined ? '1h' : '24h'),
    find: search.find ?? '',
    levels: LEVEL_PICKS.map((l) => l.id).filter((id) => search.level?.split(',').includes(id)),
    between: search.from === undefined || search.to === undefined ? null : [search.from, search.to],
  }
  const go = (s: LogSource, more: Partial<Look>, replace: boolean) =>
    void navigate({ search: searchOf(s, { ...look, ...more }), replace, resetScroll: false })
  return (
    <ServerPage
      page="/logs"
      {...(one === HOME ? {} : { sub: who(source).name })}
      state={said}
      aside={
        <>
          <LiveToggle live={live} onLive={setLive} />
          <LogMenu source={source} look={look} />
        </>
      }
    >
      <MadeOf of="logs" />
      <LogView
        key={one}
        source={source}
        look={look}
        onLook={(more) => go(source, more, true)}
        live={live}
        onLive={setLive}
        onSource={(s: Stream) => go(s, {}, false)}
        onSay={setSaid}
        pick={
          <Whose
            value={one}
            onChange={(v) => {
              const s = JSON.parse(v) as LogSource
              if ('home' in s) void navigate({ search: logSearch(s) })
              else go(s, {}, false)
            }}
          />
        }
      />
    </ServerPage>
  )
}

const KIND: [string, string][] = [
  ['container', 'Services'],
  ['stack', 'Several together'],
  ['unit', 'The server’s own work'],
  ['units', 'The server’s own work'],
  ['job', 'Files'],
]

/** Whose log: the whole home, or one of all there are. */
function Whose({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const { logs } = Route.useLoaderData()
  const runs = useRuns().value?.runs
  const who = useWho()
  const options = useMemo((): PickerGroup[] => {
    const all = new Map<string, LogSource>()
    for (const s of [...logs, ...(runs ?? []).flatMap((r) => (r.logs === null ? [] : [r.logs]))])
      all.set(JSON.stringify(s), s)
    const groups = new Map<string, { value: string; label: string }[]>([
      ['Everything', [{ value: HOME, label: 'Whole home' }]],
    ])
    for (const [key, kind] of KIND)
      for (const [v, s] of all)
        if (key in s) {
          const list = groups.get(kind) ?? []
          groups.set(kind, list)
          list.push({ value: v, label: who(s).name })
        }
    return [...groups].map(([label, o]) => ({
      label,
      options: o.sort((a, b) => a.label.localeCompare(b.label)),
    }))
  }, [logs, runs, who])
  return (
    <Picker
      aria-label="Whose log"
      value={value}
      onChange={onChange}
      options={options}
      className="w-[196px] rounded-full border-0 bg-raised font-semibold shadow-none max-rail:w-full"
    />
  )
}
