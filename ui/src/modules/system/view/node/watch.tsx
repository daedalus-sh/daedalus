import { Ago } from '../../../../components/ago'
import { Board, BoardGrid } from '../../../../components/viz'
import type { AccessorySystemData } from '../../../../lib/dashboard/accessory-system'
import { num } from '../../../../lib/format'
import { ReleaseRow } from './macos-boards'
import { CAPTION, EMPTY, LIST, NOTE } from './shared'

const SYSTEM = 'watchOS'

/** What Apple has shipped since the watchOS it last said it runs. */
export function WatchReleases({ d }: { d: AccessorySystemData }) {
  const m = d.accessory.releases
  const behind = m?.behind ?? 0
  const unlisted = m === null ? 0 : Math.max(0, behind - m.releases.length)
  return (
    <BoardGrid>
      <Board
        title={behind === 0 ? `Newer ${SYSTEM}` : `${num(behind)} newer ${SYSTEM}`}
        span={12}
        aside={
          m !== null && (
            <span className={NOTE}>
              read <Ago at={m.checkedAt} />
            </span>
          )
        }
      >
        {m === null ? (
          <p className={EMPTY}>
            {d.accessory.osVersion === null
              ? `The watch has not said which ${SYSTEM} it runs.`
              : 'Apple’s list was not read.'}
          </p>
        ) : m.error !== null ? (
          <p className={EMPTY}>{m.error}</p>
        ) : m.releases.length === 0 ? (
          <p className={EMPTY}>
            {m.current.version} is the newest {SYSTEM}.
          </p>
        ) : (
          <ul className={LIST}>
            {m.releases.map((r) => (
              <ReleaseRow key={r.version} r={r} label={SYSTEM} major={false} bare={r.summary} />
            ))}
          </ul>
        )}
        {unlisted > 0 && (
          <p className={CAPTION}>And {num(unlisted)} older, between these and the one it runs.</p>
        )}
      </Board>
    </BoardGrid>
  )
}
