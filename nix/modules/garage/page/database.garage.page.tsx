import { TWO } from '@daedalus/ui/components/figure'
import { Face } from '@daedalus/ui/components/home/rows'
import { LogBoard } from '@daedalus/ui/components/logs'
import { PageState } from '@daedalus/ui/components/parts'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { useAddress } from '@daedalus/ui/components/server/addresses'
import { compareOf, Open, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import {
  CELL_NAME,
  CELL_QUIET,
  CELL_SUB,
  TABLE,
  TABLE_EMPTY,
  TABLE_HEAD,
  TABLE_ROW,
} from '@daedalus/ui/components/table'
import { MONO } from '@daedalus/ui/components/tokens'
import { Dot, Facts, Section } from '@daedalus/ui/components/viz'
import { cn } from '@daedalus/ui/lib/cn'
import { bytes, DASH, duration, num, pct } from '@daedalus/ui/lib/format'
import type { DatabaseData } from '@daedalus/ui/modules/database/data'
import { FolderClosed } from 'lucide-react'
import type { ReactNode } from 'react'

// Server › Storage › Files: the files of the apps, each app in a place of its own.

type Garage = Extract<DatabaseData, { tab: 'garage' }>

/** The sizes are copied every five minutes; past this they are old. */
const STALE_AFTER_S = 20 * 60

const warn = (on: boolean, v: ReactNode, state: 'warn' | 'bad' = 'warn') =>
  on ? (
    <span className="inline-flex items-center gap-2">
      <Dot state={state} />
      {v}
    </span>
  ) : (
    v
  )

function GarageView({ d }: { d: Garage }) {
  const { totals: t } = d
  const used =
    t.diskAvail !== null && t.diskTotal !== null && t.diskTotal > 0
      ? ((t.diskTotal - t.diskAvail) / t.diskTotal) * 100
      : null
  const lost = t.erroredBlocks ?? 0
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={d.available === false || lost > 0 ? 'bad' : d.available ? 'ok' : 'off'} />
          {d.available === false
            ? 'Garage does not answer'
            : lost > 0
              ? `${num(lost)} pieces cannot be read`
              : `${num(t.objects)} files, ${bytes(t.bytes)}`}
        </span>
      </PageState>
      <ServiceHead
        logo="/icon-garage.svg"
        name="Garage"
        version={d.gap.installed ?? d.version}
        versionNote="keeps the files of your apps"
        verdict={verdictOf(d.gap)}
        compare={compareOf(d.gap, 'from Garage’s own site')}
        lede="Keeps the files of your apps"
        actions={d.console === null ? undefined : <Open name="Garage" host="garage" />}
      />
      <Buckets rows={d.buckets} />
      <div className={cn(TWO, 'mt-11')}>
        <Section title="Right now">
          <Facts
            list
            rows={[
              { k: 'Requests an hour', v: num(t.requestsPerHour) },
              { k: 'Failed an hour', v: num(t.errorsPerHour) },
              { k: 'Its disk is full to', v: pct(used, 0) },
              {
                k: 'Sizes read',
                v:
                  d.bucketsAge === null
                    ? DASH
                    : warn(d.bucketsAge > STALE_AFTER_S, `${duration(d.bucketsAge)} ago`),
              },
            ]}
          />
        </Section>
        <Section title="How it keeps them">
          <Facts
            list
            rows={[
              { k: 'Pieces that cannot be read', v: warn(lost > 0, num(t.erroredBlocks), 'bad') },
              { k: 'Pieces waiting', v: num(t.resyncQueue) },
              {
                k: 'Address, at home only',
                v: <span className={MONO}>{d.s3Url.replace(/^https:\/\//, '')}</span>,
              },
              ...(d.console === null
                ? []
                : [
                    {
                      k: 'Its page in the browser',
                      v:
                        d.console.up === false
                          ? warn(true, 'Not running', 'bad')
                          : (d.console.gap.installed ?? d.console.version ?? DASH),
                    },
                  ]),
            ]}
          />
          <p className="explain">
            Each piece is kept once, so one that cannot be read is lost here, and comes back from an
            older moment. Your own tools reach it at the address above, path-style, in the region
            garage. Its page is open to the owner only, who can see and change everything there.
          </p>
        </Section>
      </div>
      <Changelog
        gap={d.gap}
        foot={
          <p className="explain">
            From Garage’s own site. A newer Garage changes how the files are kept when it first
            starts, and there is no way back: that is why its update asks for its name to be typed.
          </p>
        }
      />
      {d.console !== null && <Changelog gap={d.console.gap} title="Its page in the browser" />}
      <LogBoard
        source={{ container: 'garage' }}
        title="What Garage wrote"
        neighbours={[
          ...(d.console === null
            ? []
            : [
                {
                  source: { container: 'garage-ui' },
                  label: 'Console',
                  role: 'its own page in the browser',
                  note: 'Its sign-ins through the identity provider, and every admin call it makes on someone’s behalf. A login refused for a missing group says so here, with the groups the token carried.',
                },
              ]),
          {
            source: { units: 'garage-.+\\.service' },
            label: 'Setting up',
            role: 'makes a place and a key for each app',
            note: 'The cluster bootstrap (the RPC secret and metrics token, once), one bootstrap per bucket (the bucket, its key, the grant and the lifecycle rule — where an app that cannot reach its bucket goes wrong first), the console’s token, and the five-minute copy of per-bucket usage behind the table above.',
          },
        ]}
      />
    </>
  )
}

const GRID = cn(
  'grid items-center gap-x-6',
  'grid-cols-[minmax(0,1.6fr)_7rem_9rem_5rem_8rem]',
  '@max-[40rem]/table:grid-cols-[minmax(0,1fr)_auto]',
)
const MID = '@max-[40rem]/table:hidden'

function Buckets({ rows }: { rows: Garage['buckets'] }) {
  const who = useAddress()
  return (
    <Section title="Files of your apps">
      <ul className={TABLE} aria-label="Files of your apps">
        <li aria-hidden="true" className={cn(GRID, TABLE_HEAD)}>
          <span>Of</span>
          <span className={cn(MID, 'text-right')}>Files</span>
          <span className={cn(MID, 'text-right')}>Not finished</span>
          <span className={cn(MID, 'text-right')}>Keys</span>
          <span className="text-right">Size</span>
        </li>
        {rows.length === 0 && <li className={TABLE_EMPTY}>No sizes yet</li>}
        {rows.map((b) => {
          const open = b.unfinishedUploads ?? 0
          return (
            <li key={b.name} className={cn(GRID, TABLE_ROW)}>
              <span className="flex min-w-0 items-center gap-3">
                <Face owner={who(b.name).owner} icon={FolderClosed} size={26} />
                <span className="min-w-0">
                  <span className={cn(CELL_NAME, 'block')}>{b.name}</span>
                  <span className={cn(CELL_SUB, 'hidden @max-[40rem]/table:block')}>
                    {`${num(b.objects)} files`}
                    {open > 0 && `, ${num(open)} not finished`}
                  </span>
                </span>
              </span>
              <span className={cn(CELL_QUIET, MID, 'text-right')}>{num(b.objects)}</span>
              <span className={cn(CELL_QUIET, MID, 'text-right')}>
                {warn(open > 0, open > 0 ? `${num(open)}, ${bytes(b.unfinishedBytes)}` : num(open))}
              </span>
              <span className={cn(CELL_QUIET, MID, 'text-right')}>
                {warn((b.keys ?? 1) > 1, num(b.keys))}
              </span>
              <span className="text-right text-foreground text-ui tabular-nums">
                {bytes(b.bytes)}
                {b.quotaBytes !== null && (
                  <span className="text-muted-foreground">{` of ${bytes(b.quotaBytes)}`}</span>
                )}
              </span>
            </li>
          )
        })}
      </ul>
      <p className="explain">
        Each app has one place with its name, and one key to it. A second key was given by hand. A
        file that is not finished was cut off on its way, and takes room until the app throws it
        away. The place of an app that is gone stays until someone empties it.
      </p>
    </Section>
  )
}

export default function GaragePage({ data }: { data: Garage }) {
  return <GarageView d={data} />
}
