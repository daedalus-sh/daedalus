import { useState } from 'react'
import type { Happened } from '../../host/controller/generated'
import { cn } from '../../lib/cn'
import { DASH, duration, num } from '../../lib/format'
import { dayOf, lineOf, timeOf } from '../../lib/home'
import type { ModuleManifest } from '../../lib/modules/manifest'
import type { UpdatesData } from '../../modules/system/data/updates'
import { RestartControl } from '../../modules/system/view/restart'
import { More } from '../cut'
import { NoRows } from '../home/rows'
import { ServerPage } from '../parts'
import { useNow } from '../poll'
import { useModules } from '../tab-status'
import { CELL_NAME, CELL_QUIET, TABLE, TABLE_HEAD, TABLE_ROW } from '../table'
import { Dot, Facts, Section } from '../viz'
import { MadeOf } from './made-of'
import { useHost, useManyEvents, useRuns, useUpdates } from './reads'
import { RunsLine } from './running'

// The operating system: what it is, how to restart it, and the states it can go back to.

const FEW = 10
const GRID =
  'grid grid-cols-[90px_minmax(0,1fr)_170px_70px] gap-x-6 max-rail:grid-cols-[minmax(0,1fr)_auto] max-rail:gap-x-3'

export function Nixos() {
  const { value: host, failed } = useHost()
  const now = useNow(true) ?? Date.now()
  const restart = useRuns().value?.runs.find((r) => /reboot/.test(r.id) && r.nextAt !== null)
  const nixos: UpdatesData['nixos'] | undefined = useUpdates().value?.nixos
  return (
    <ServerPage page="/server/nixos" state={<RunsLine />}>
      <MadeOf of="system" />
      <div className="flex flex-col gap-11">
        <div className="grid grid-cols-2 gap-x-16 gap-y-11 @max-[52rem]/page:grid-cols-1">
          <Section title="Now" place="server/system/nixos#Now">
            <Facts
              list
              rows={[
                {
                  k: 'NixOS',
                  v: nixos === undefined ? DASH : `${nixos.release} ${nixos.codeName}`.trim(),
                },
                { k: 'Kernel', v: host?.kernel ?? DASH },
                ...(nixos === undefined || host === null || nixos.kernel === host.kernel
                  ? []
                  : [{ k: 'Next kernel', v: `${nixos.kernel}, at the restart` }]),
                { k: 'On for', v: duration(host?.uptimeSeconds) },
                {
                  k: 'Next restart',
                  v:
                    restart?.nextAt == null
                      ? 'None is planned'
                      : `${dayOf(restart.nextAt, now) === 'Today' ? 'Today' : 'Tonight'} at ${timeOf(restart.nextAt)}`,
                },
              ]}
            />
          </Section>
          <Section
            title="Restart"
            note="Everything stops for a couple of minutes, and names stop working in the whole house."
            place="server/system/nixos#Restart"
          >
            <RestartControl
              containers={host?.containers.total ?? null}
              uptimeSeconds={host?.uptimeSeconds ?? null}
            />
          </Section>
        </div>
        <Section
          title="Go back to"
          note="Restart the server and choose one in its start menu, which shows the newest 10."
          place="server/system/nixos#Go back to"
        >
          {host === null ? (
            <NoRows failed={failed} n={6} />
          ) : (
            <States all={[...host.generations].reverse()} now={now} />
          )}
        </Section>
      </div>
    </ServerPage>
  )
}

/** What was changed in the minutes before a state was made. */
function madeBy(
  at: number,
  events: readonly Happened[],
  modules: readonly ModuleManifest[],
): string | null {
  const e = events.find(
    (x) =>
      (x.kind === 'update' || x.kind === 'settings') &&
      x.at <= at + 60 &&
      at - (x.endedAt ?? x.at) < 900,
  )
  if (e === undefined) return null
  const { name, what } = lineOf(e, modules)
  return e.kind === 'settings' ? what : `${name} ${what}`
}

function States({
  all,
  now,
}: {
  all: { id: number; date: string; current: boolean }[]
  now: number
}) {
  const [more, setMore] = useState(false)
  const modules = useModules()
  const events = useManyEvents().value?.events ?? []
  const list = more ? all : all.slice(0, FEW)
  return (
    <>
      <ul className={TABLE} aria-label="Go back to">
        <li className={cn(TABLE_HEAD, GRID, 'max-rail:hidden')}>
          <span>State</span>
          <span>What changed</span>
          <span className="text-right">When</span>
          <span />
        </li>
        {list.map((g) => {
          const at = new Date(g.date.replace(' ', 'T')).getTime() / 1000
          const why = madeBy(at, events, modules)
          return (
            <li key={g.id} className={cn(TABLE_ROW, GRID, 'items-center')}>
              <span className={cn(CELL_NAME, 'tabular-nums')}>{g.id}</span>
              <span className={cn(CELL_QUIET, 'truncate max-rail:order-3')}>
                {why ?? (g.current ? 'Runs now' : '')}
              </span>
              <span className={cn(CELL_QUIET, 'text-right max-rail:text-left')}>
                {Number.isFinite(at) ? `${dayOf(at, now)}, ${timeOf(at)}` : g.date}
              </span>
              <span className="inline-flex items-center justify-end gap-2 text-ui">
                {g.current && (
                  <>
                    <Dot state="ok" />
                    Now
                  </>
                )}
              </span>
            </li>
          )
        })}
      </ul>
      <More shown={list.length} total={all.length} onAll={() => setMore(true)} />
      <p className="sr-only">{`${num(all.length)} on the disk`}</p>
    </>
  )
}
