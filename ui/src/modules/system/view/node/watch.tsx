import { Ago } from '../../../../components/ago'
import { Nothing, Wrong } from '../../../../components/device/kit'
import { Section } from '../../../../components/viz'
import type { AccessorySystemData } from '../../../../lib/dashboard/accessory-system'
import { num } from '../../../../lib/format'
import { ReleaseList, ReleaseRow } from './releases'

const SYSTEM = 'watchOS'

/** What Apple has shipped since the watchOS it last said it runs. */
export function WatchReleases({ d }: { d: AccessorySystemData }) {
  const m = d.accessory.releases
  const unlisted = m === null ? 0 : Math.max(0, (m.behind ?? 0) - m.releases.length)
  return (
    <Section
      title={`Newer ${SYSTEM}`}
      place="device/overview#Newer"
      aside={
        m !== null && (
          <>
            Apple’s list, read <Ago at={m.checkedAt} />
          </>
        )
      }
    >
      {m === null ? (
        <Nothing>
          {d.accessory.osVersion === null
            ? `The watch has not said which ${SYSTEM} it runs.`
            : 'Apple’s list was not read.'}
        </Nothing>
      ) : m.error !== null ? (
        <Wrong>{m.error}</Wrong>
      ) : m.releases.length === 0 ? (
        <Nothing>
          {m.current.version} is the newest {SYSTEM}.
        </Nothing>
      ) : (
        <ReleaseList>
          {m.releases.map((r) => (
            <ReleaseRow key={r.version} r={r} label={SYSTEM} bare={r.summary} />
          ))}
        </ReleaseList>
      )}
      {unlisted > 0 && (
        <Nothing>And {num(unlisted)} older, between these and the one it runs.</Nothing>
      )}
    </Section>
  )
}
