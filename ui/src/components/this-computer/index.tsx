import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { Computer } from '../../lib/client/computer'
import { useResolvedScheme } from '../../lib/scheme'
import { DEFAULT_THEME, presetById, themeCss } from '../../lib/theme'
import { toneStyle } from '../../lib/tone'
import { Measure, PageHead } from '../page'
import { SEGMENT_ITEM, SEGMENT_ITEM_ON, SEGMENT_TRACK } from '../tokens'
import { Button } from '../ui/button'
import { AppSettings } from './app-settings'
import { Join } from './join'
import { LogTab } from './log'
import { Machine } from './machine'
import { Overview } from './overview'
import { type Box, type Here, useBox, useComputer } from './use-computer'
import { isJoined, linkWords } from './words'
import { Work } from './work'

// The computer the app runs on. It asks the box for nothing, so it is what the
// app shows when there is no box to show: not joined yet, or out of reach. It
// stands outside the router, whose pages all begin by asking the box.

export const THIS_COMPUTER = '/this-computer'

const TABS = [
  ['overview', 'Overview'],
  ['work', 'Work'],
  ['machine', 'Machine'],
  ['log', 'Log'],
  ['settings', 'Settings'],
] as const
type Tab = (typeof TABS)[number][0]

/** Where to go once the box answers: a path of this app, never an address. */
function backTo(search: string): string | null {
  const back = new URLSearchParams(search).get('back')
  return back?.startsWith('/') === true && !back.startsWith('//') ? back : null
}

export function ThisComputerPage({ computer }: { computer: Computer }) {
  const { here, said } = useComputer(computer)
  const letIn = here !== null && here.c.device !== null
  const box = useBox(letIn)
  const back = useRef(backTo(window.location.search))
  // An app let in from here goes straight to the box's screens.
  if (here !== null && !letIn) back.current ??= '/'
  useEffect(() => {
    if (box === 'here' && letIn && back.current !== null) window.location.replace(back.current)
  }, [box, letIn])

  const scheme = useResolvedScheme(here?.c.prefs.theme ?? 'system')
  useLayoutEffect(() => {
    document.documentElement.dataset.theme = scheme
  }, [scheme])
  return (
    <>
      <style>{themeCss(presetById(DEFAULT_THEME.presetId))}</style>
      <main className="mx-auto min-h-dvh max-w-[76rem] px-8 py-8 max-[40rem]:px-4">
        {here === null ? (
          <p className="text-muted-foreground text-sm">{said?.text ?? 'Reading this computer…'}</p>
        ) : (
          <Page here={here} box={letIn ? box : null} />
        )}
        {here !== null && said !== null && (
          <p
            role="status"
            style={toneStyle(said.tone)}
            className="fixed right-6 bottom-6 z-50 m-0 max-w-[32rem] whitespace-pre-wrap rounded-xl border border-hairline bg-popover px-4 py-3 text-(--tone) text-sm shadow-(--float-shadow) [overflow-wrap:anywhere]"
          >
            {said.text}
          </p>
        )}
      </main>
    </>
  )
}

function Page({ here, box }: { here: Here; box: Box | null }) {
  const { c } = here
  const [tab, setTab] = useState<Tab>('overview')
  const link = linkWords(c)
  const name = c.dashboard?.status.hostname ?? 'This computer'
  const outside = box === null || box === 'removed'
  // Nothing to look at yet: joining is the whole page.
  if (outside && c.dashboard !== null && !isJoined(c))
    return (
      <Measure className="mx-auto pt-[12vh]">
        <PageHead title={name}>{link.sub}</PageHead>
        <Join here={here} removed={box === 'removed'} />
      </Measure>
    )
  return (
    <>
      <PageHead
        title={name}
        aside={
          <>
            <span className="flex items-center gap-2 text-[0.84rem]" style={toneStyle(link.tone)}>
              <span className="size-2 rounded-full bg-(--tone)" aria-hidden="true" />
              {link.title}
            </span>
            {box === 'here' && (
              <Button asChild size="sm" className="ml-auto">
                <a href="/">Open Daedalus</a>
              </Button>
            )}
          </>
        }
      >
        {link.sub}
      </PageHead>
      {box === 'away' && (
        <p className="mb-6 rounded-xl border border-hairline bg-surface px-4 py-3 text-[0.84rem] text-muted-foreground">
          The box is out of reach. This page works without it, and Daedalus comes back by itself
          when the box answers.
        </p>
      )}
      {c.switchedOff && (
        <Button className="mb-6" onClick={() => here.ask({ do: 'open_login_items' })}>
          Open Login Items
        </Button>
      )}
      {outside && (
        <div className="mb-6">
          <Join here={here} removed={box === 'removed'} />
        </div>
      )}
      <div className={`${SEGMENT_TRACK} mb-6`} role="tablist" aria-label="This computer">
        {TABS.map(([id, label]) => (
          <button
            key={id}
            type="button"
            role="tab"
            aria-selected={tab === id}
            className={`${SEGMENT_ITEM} ${tab === id ? SEGMENT_ITEM_ON : ''}`}
            onClick={() => setTab(id)}
          >
            {label}
          </button>
        ))}
      </div>
      {tab === 'log' ? (
        <LogTab lines={here.log} />
      ) : tab === 'settings' ? (
        <AppSettings here={here} />
      ) : c.dashboard === null ? (
        <p className="text-muted-foreground text-sm">
          Everything here is read from the service. The log and the settings still work.
        </p>
      ) : tab === 'overview' ? (
        <Overview here={here} d={c.dashboard} />
      ) : tab === 'work' ? (
        <Work here={here} d={c.dashboard} />
      ) : (
        <Machine d={c.dashboard} />
      )}
    </>
  )
}
