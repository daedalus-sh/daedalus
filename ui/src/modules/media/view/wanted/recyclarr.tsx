// Wanted › Recyclarr: the quality profiles it syncs into the *arrs.

import { LogBoard } from '../../../../components/logs'
import { Changelog } from '../../../../components/release-notes'
import { compareOf, ServiceHead, SOURCE_NOTE, verdictOf } from '../../../../components/service-head'
import { Board, BoardGrid, Chip, Measures } from '../../../../components/viz'
import { cn } from '../../../../lib/cn'
import { num } from '../../../../lib/format'
import { dated } from '../../../../lib/home'
import {
  CELL_NAME,
  CELL_QUIET,
  FOOT,
  MONO,
  NOTE,
  PHONE_SUB,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW,
  TableSection,
  VERSION_SNAPSHOT,
  WRAP_PHONE,
} from '../shared'
import type { Wanted } from './shared'

/* Instance, then what the run changed and what it left alone. */
const SYNC_GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1fr)_12rem_9rem]',
  '@max-[38rem]/table:grid-cols-[minmax(0,1fr)_auto]',
)

/** `sonarr-main` is the one Sonarr there is. */
const named = (instance: string): string => {
  const name = instance.replace(/-main$/, '')
  return name.charAt(0).toUpperCase() + name.slice(1)
}

export function RecyclarrPage({ d }: { d: Wanted['recyclarr'] }) {
  const recyclarr = d

  return (
    <>
      <ServiceHead
        logo="/icon-recyclarr.svg"
        name="Recyclarr"
        version={recyclarr.running.version}
        versionNote={SOURCE_NOTE[recyclarr.running.source]}
        verdict={verdictOf(recyclarr.gap)}
        compare={compareOf(
          recyclarr.gap,
          recyclarr.running.revision === null
            ? 'the image’s OCI label, since the pin is a bare major'
            : `the image’s OCI label, built from ${recyclarr.running.revision}`,
        )}
        lede={
          <>
            Syncs the TRaSH Guides into Sonarr and Radarr nightly: custom formats, their scores and
            the quality sizes. A profile that reverts after a hand edit was this.
          </>
        }
        state={
          recyclarr.lastRun === null ? (
            <Chip tone="muted">
              {recyclarr.logState === 'disabled' || recyclarr.logState === 'unavailable'
                ? 'History unavailable'
                : 'No run recorded'}
            </Chip>
          ) : (
            <Chip tone={recyclarr.lastRun.ok ? 'ok' : 'bad'}>
              {recyclarr.lastRun.ok ? 'Last run fine' : 'Last run failed'}
            </Chip>
          )
        }
      />

      <BoardGrid>
        <TableSection
          title="Last sync"
          note={recyclarr.lastRun === null ? undefined : dated(recyclarr.lastRun.day)}
          foot={
            <p className={FOOT}>
              The last run&rsquo;s numbers, not a total: a nightly job that changed two formats
              every night for a week did not change fourteen. Read out of its log, because Recyclarr
              has no API, no metrics and no interface.
            </p>
          }
        >
          <ul className={TABLE} aria-label="Last sync">
            {recyclarr.synced.length > 0 && (
              <li aria-hidden="true" className={cn(SYNC_GRID, TABLE_HEAD)}>
                <span>In</span>
                <span className="text-right">Changed</span>
                <span className="text-right @max-[38rem]/table:hidden">Already right</span>
              </li>
            )}
            {recyclarr.synced.length === 0 ? (
              <li className={TABLE_EMPTY}>
                {recyclarr.logState === 'disabled' || recyclarr.logState === 'unavailable'
                  ? 'Sync history is unavailable.'
                  : 'No sync recorded lately.'}
              </li>
            ) : (
              recyclarr.synced.map((s) => (
                <li key={s.instance} className={cn(SYNC_GRID, TABLE_ROW)}>
                  <div className="min-w-0">
                    <span className={cn(CELL_NAME, WRAP_PHONE, 'block')}>{named(s.instance)}</span>
                    <p className={PHONE_SUB}>{num(s.skipped)} already right</p>
                  </div>
                  {/* A change is the reading; nothing changed is the norm. */}
                  <span
                    className={cn(CELL_QUIET, 'text-right', s.updated > 0 && 'text-foreground')}
                  >
                    {s.updated === 0 ? 'Nothing' : num(s.updated)}
                  </span>
                  <span className={cn(CELL_QUIET, 'text-right @max-[38rem]/table:hidden')}>
                    {num(s.skipped)}
                  </span>
                </li>
              ))
            )}
          </ul>
        </TableSection>

        <Board title="Errors" span={12}>
          <Measures
            items={[
              {
                k: `In the last ${String(d.days)} days`,
                v: num(recyclarr.errors),
                tone: (recyclarr.errors ?? 0) > 0 ? 'warn' : undefined,
              },
            ]}
          />
          <p className={FOOT}>
            It runs once a day and exits. There is no process to probe between runs, so the only
            evidence it is working is the line its cron wrapper writes when it finishes.
          </p>
        </Board>

        <Changelog
          gap={recyclarr.gap}
          span={8}
          aside={
            recyclarr.running.revision === null ? (
              <span className={NOTE}>recyclarr/recyclarr</span>
            ) : (
              <span className={cn(NOTE, MONO)}>{recyclarr.running.revision}</span>
            )
          }
          foot={
            <p className={FOOT}>
              Recyclarr is pinned to a bare major (<span className={MONO}>:8</span>), which is a
              channel rather than a version. It prints no banner, exposes no API and logs nothing
              about itself. This page used to say its version could not be established. It can: the
              image records it, along with the commit it was built from.
            </p>
          }
        />

        <LogBoard
          source={{ container: 'recyclarr' }}
          title="Recyclarr logs"
          neighbours={[VERSION_SNAPSHOT]}
        />
      </BoardGrid>
    </>
  )
}
