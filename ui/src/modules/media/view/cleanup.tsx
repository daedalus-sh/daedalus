import { LogBoard } from '../../../components/logs'
import { Changelog } from '../../../components/release-notes'
import {
  compareOf,
  freshnessRow,
  Open,
  ServiceHead,
  SOURCE_NOTE,
  verdictOf,
} from '../../../components/service-head'
import { Board, BoardGrid, Chip, Measures } from '../../../components/viz'
import { num } from '../../../lib/format'
import { withOptions } from '../../../lib/modules/tabs'
import type { MediaData } from '../data'
import { EMPTY, FOOT, MONO, NOTE, PROV, PROVS, VERSION_SNAPSHOT } from './shared'

/* ── Cleanup: Cleanuparr, Janitorr ────────────────────────────────────── */

type Cleanup = Extract<MediaData, { tab: 'cleanup' }>

export const CleanupView = withOptions<Cleanup>(
  ({ data: d, option }) =>
    option === 'janitorr' ? <JanitorrPage d={d} /> : <CleanuparrPage d={d} />,
  [
    {
      value: 'cleanuparr',
      label: 'Cleanuparr',
      dot: (d) => d.cleanuparr.removed !== null,
    },
    // Whether it has spoken in the last day: Janitorr announces its schedules every hour.
    { value: 'janitorr', label: 'Janitorr', dot: (d) => d.janitorr.schedules.length > 0 },
  ],
)

function CleanuparrPage({ d }: { d: Cleanup }) {
  const { cleanuparr } = d
  const window = `Last ${String(d.days)} days`

  return (
    <>
      <ServiceHead
        logo="/icon-cleanuparr.webp"
        name="Cleanuparr"
        version={cleanuparr.version}
        versionNote="the version set here"
        verdict={verdictOf(cleanuparr.gap)}
        compare={compareOf(
          cleanuparr.gap,
          'the image tag, since the API that reported it is closed',
        )}
        lede={
          <>
            Unsticks the download queues: strikes items that stop moving, blocks the ones that keep
            returning, and asks the *arr for another. Why Wanted&rsquo;s queues are usually empty.
          </>
        }
        actions={<Open name="Cleanuparr" host="cleanuparr" />}
      />

      <BoardGrid>
        <Board title="What it did" span={12} aside={<span className={NOTE}>{window}</span>}>
          <Measures
            items={[
              { k: 'Stuck items removed', v: num(cleanuparr.removed) },
              {
                k: 'Blocked, they kept coming back',
                v: num(cleanuparr.blocked),
                tone: (cleanuparr.blocked ?? 0) > 0 ? 'warn' : undefined,
              },
              { k: 'Searches for another', v: num(cleanuparr.searches) },
            ]}
          />
          <p className={FOOT}>
            Counted out of its own log lines in Loki. Cleanuparr publishes no metrics and 2.10.1
            closed the API that used to report this, so these three phrases are the interface.
          </p>
          {/* Was a board of its own holding only this paragraph, which folds:
              an empty panel until its ⓘ was pressed. It explains the figures
              above, so it folds with them. */}
          <p className={FOOT}>
            A download that stalls does not fail. It sits in the queue at 97% forever, and the *arr
            goes on believing the episode is handled. Nothing else on the home computer notices.
            Cleanuparr strikes it, removes it, blocks the release and asks for another one.
          </p>
        </Board>

        <Changelog gap={cleanuparr.gap} span={12} />

        <LogBoard source={{ container: 'cleanuparr' }} title="Cleanuparr logs" />
      </BoardGrid>
    </>
  )
}

function JanitorrPage({ d }: { d: Cleanup }) {
  const { janitorr } = d
  const armed = janitorr.schedules.filter((s) => s.enabled).length

  return (
    <>
      <ServiceHead
        logo="/icon-janitorr.webp"
        name="Janitorr"
        version={janitorr.running.version}
        versionNote={SOURCE_NOTE[janitorr.running.source]}
        verdict={verdictOf(janitorr.gap, janitorr.freshness)}
        compare={[
          ...compareOf(
            janitorr.gap,
            janitorr.running.revision === null
              ? 'the image’s OCI label, since the tag is a channel'
              : `the image’s OCI label, built from ${janitorr.running.revision}`,
          ),
          ...freshnessRow(janitorr.freshness),
        ]}
        lede={
          <>
            Retention: deletes what nobody has watched, on a schedule. Running in dry-run, so it
            decides and then does nothing. Its log is the whole of its output.
          </>
        }
        state={
          <Chip tone={armed === 0 ? 'muted' : 'warn'}>
            {armed === 0 ? 'Only tries, deletes nothing' : `${String(armed)} armed`}
          </Chip>
        }
      />

      <BoardGrid>
        <Board title="Schedules" span={6} aside="Told every hour">
          {janitorr.schedules.length === 0 ? (
            <p className={EMPTY}>
              {d.logState === 'disabled' || d.logState === 'unavailable'
                ? 'Schedule history is unavailable.'
                : 'Nothing in a day.'}
            </p>
          ) : (
            <ul className={PROVS}>
              {janitorr.schedules.map((s) => (
                <li key={s.name} className={PROV}>
                  <Chip tone={s.enabled ? 'warn' : 'muted'}>{s.enabled ? 'On' : 'Off'}</Chip>
                  <span className="first-letter:uppercase">{s.name} cleanup</span>
                </li>
              ))}
            </ul>
          )}
          <p className={FOOT}>
            The schedules that announce themselves, every hour, whether or not they do anything. Off
            here is what a deliberately disarmed retention service looks like, and without this
            panel it is indistinguishable from a broken one. It is not a list of everything Janitorr
            can do: its media-based cleanup says nothing either way on the home computer, which is
            why the count beside this one is the backstop.
          </p>
        </Board>

        <Board title="Would delete" span={6} aside={armed === 0 ? 'It only tries' : undefined}>
          <Measures
            items={[{ k: `In the last ${String(d.days)} days`, v: num(janitorr.wouldDelete) }]}
          />
          <p className={FOOT}>
            Dry-run: nothing is removed, so this is what it decided it would take if it were armed.
            The image is pinned to a moving <span className={MONO}>jvm-stable</span>, which carries
            no version; the one in the header comes from the image&rsquo;s own OCI label.
          </p>
        </Board>

        <Changelog
          gap={janitorr.gap}
          span={12}
          aside={<span className={NOTE}>Schaka/janitorr</span>}
        />

        <LogBoard
          source={{ container: 'janitorr' }}
          title="Janitorr logs"
          neighbours={[VERSION_SNAPSHOT]}
        />
      </BoardGrid>
    </>
  )
}
