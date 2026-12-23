import { Link } from '@tanstack/react-router'
import type { ReactNode } from 'react'
import type { Says } from '../../lib/app-groups'
import type { AppListData, AppListRow } from '../../lib/apps/replies'
import { cn } from '../../lib/cn'
import { type AppStage, isAppStage } from '../../lib/stage'
import { Ago } from '../ago'
import { AppIcon } from '../controls'
import {
  CELL_MONO,
  CELL_QUIET,
  TABLE,
  TABLE_HEAD,
  TABLE_LINK,
  TABLE_ROW,
  TABLE_ROW_LINK,
} from '../table'
import { Dot, Spark } from '../viz'
import { CloneButton } from '../workspace'
import { State } from './tiles'

type Site = AppListData['external'][number]

/** Name · address · who can open it · visits · put live · how it is. */
const GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,2.2fr)_minmax(0,1.4fr)_6rem_7rem_6rem_8rem]',
  '@max-[60rem]/table:grid-cols-[minmax(0,1fr)_6rem_7rem_8rem]',
  '@max-[38rem]/table:grid-cols-[minmax(0,1fr)_7rem]',
)
const WIDE = '@max-[60rem]/table:hidden'
const MID = '@max-[38rem]/table:hidden'

const WHO: Record<AppStage, string> = { live: 'Anyone', lab: 'At home', off: 'Nobody' }

function Name({ face, link, line }: { face: ReactNode; link: ReactNode; line: ReactNode }) {
  return (
    <span className="flex min-w-0 items-center gap-3">
      {face}
      <span className="min-w-0">
        <span className="block truncate font-semibold text-body">{link}</span>
        <span className="block truncate text-muted-foreground text-ui">{line}</span>
      </span>
    </span>
  )
}

/** An address, its shared part quiet: the first word is what tells two apart. */
function Host({ host }: { host: string }) {
  const dot = host.indexOf('.')
  return (
    <a
      href={`https://${host}`}
      target="_blank"
      rel="noreferrer"
      className={cn(CELL_MONO, WIDE, 'relative z-10 text-foreground')}
    >
      {dot < 0 ? host : host.slice(0, dot)}
      {dot >= 0 && <span className="text-muted-foreground">{host.slice(dot)}</span>}
    </a>
  )
}

const moves = (v: readonly number[]) => v.length > 1 && Math.max(...v) - Math.min(...v) > 0.01

/** Your own apps and sites with what there is to know of each. */
export function OwnList({
  apps,
  sites,
  said,
}: {
  apps: readonly AppListRow[]
  sites: readonly Site[]
  said: (a: AppListRow) => Says | null
}) {
  return (
    <ul className={TABLE} aria-label="Your apps">
      <li className={cn(GRID, TABLE_HEAD)}>
        <span>App</span>
        <span className={WIDE}>Address</span>
        <span className={MID}>Who opens it</span>
        <span className={MID}>Visits a minute</span>
        <span className={WIDE}>Put live</span>
        <span />
      </li>
      {apps.map((a) => (
        <li key={a.name} className={cn(GRID, TABLE_ROW, TABLE_ROW_LINK)}>
          <Name
            face={<AppIcon name={a.name} hasIcon={a.hasIcon} size={32} />}
            link={
              <Link
                to="/apps/$name"
                params={{ name: a.name }}
                search={{ tab: 'overview' as const }}
                className={TABLE_LINK}
              >
                {a.name}
              </Link>
            }
            line={a.description}
          />
          <Host host={a.hostname} />
          <span className={cn(CELL_QUIET, MID)}>{WHO[isAppStage(a.stage) ? a.stage : 'lab']}</span>
          <span className={cn(MID, 'flex min-w-0 items-center gap-2.5')}>
            <span className={cn(CELL_QUIET, 'w-8 flex-none')}>
              {a.status.rpm === null ? '' : a.status.rpm.toFixed(1)}
            </span>
            {moves(a.status.spark) && (
              <Spark values={a.status.spark} tone="muted" width={52} height={16} />
            )}
          </span>
          <span className={cn(CELL_QUIET, WIDE)} title={a.deployed?.digest}>
            {a.deployed !== null &&
              (a.deployed.result === 'failed' ? (
                <span className="text-danger-ink">
                  Failed <Ago at={a.deployed.at} />
                </span>
              ) : (
                <Ago at={a.deployed.at} />
              ))}
          </span>
          <Standing a={a} says={said(a)} />
        </li>
      ))}
      {sites.map((e) => (
        <li key={e.id} className={cn(GRID, TABLE_ROW, TABLE_ROW_LINK)}>
          <Name
            face={<AppIcon name={e.id} hasIcon={e.hasIcon} size={32} />}
            link={
              <Link to="/apps/offbox/$id" params={{ id: e.id }} className={TABLE_LINK}>
                {e.name}
              </Link>
            }
            line={[e.platform, e.repo, e.description].filter(Boolean).join(', ')}
          />
          <Host host={e.host} />
          <span className={cn(CELL_QUIET, MID)}>Anyone</span>
          <span className={cn(MID, 'relative z-10')}>
            {e.repo !== null && e.workspace === null && (
              <CloneButton repo={e.repo} cloned={false} />
            )}
          </span>
          <span className={cn(CELL_QUIET, WIDE)} title={e.deployed?.sha ?? undefined}>
            {e.deployed !== null && <Ago at={e.deployed.at} />}
          </span>
          <span className="flex min-w-0 flex-col text-ui">
            {e.state === 'failed' && (
              <span className="flex items-center gap-2">
                <Dot state="bad" /> Not published
              </span>
            )}
            {e.state === 'building' && (
              <span className="flex items-center gap-2">
                <Dot state="run" /> Building
              </span>
            )}
            {e.warnings.map((w) => (
              <span key={w} className="flex min-w-0 items-center gap-2">
                <Dot state="warn" /> <span className="truncate">{w}</span>
              </span>
            ))}
            {e.state !== 'failed' && e.state !== 'building' && e.warnings.length === 0 && (
              <span className="text-muted-foreground">Site</span>
            )}
          </span>
        </li>
      ))}
    </ul>
  )
}

function Standing({ a, says }: { a: AppListRow; says: Says | null }) {
  if (says !== null) return <State says={says} />
  if (!a.managedInNix && a.drift.length > 0)
    return (
      <span className="text-muted-foreground text-ui" title={`Changed: ${a.drift.join(', ')}`}>
        Change waits
      </span>
    )
  return <span className="text-muted-foreground text-ui">Running</span>
}

/** Why sites kept elsewhere may be missing, with where that is set right. */
export function SiteNotes({ notes }: { notes: AppListData['offboxStatus'] }) {
  const wrong = notes.filter((n) => n.state !== 'ok')
  if (wrong.length === 0) return null
  return (
    <ul className="m-0 flex list-none flex-col gap-1 p-0 text-muted-foreground text-ui">
      {wrong.map((n) => (
        <li key={`${n.platform} ${n.account ?? ''} ${n.detail ?? ''}`}>
          {n.account === null ? n.platform : `${n.platform}, ${n.account}`}: {n.detail}{' '}
          {n.state !== 'error' && (
            <Link to="/settings" search={{ tab: 'accounts' }}>
              See accounts
            </Link>
          )}
        </li>
      ))}
    </ul>
  )
}
