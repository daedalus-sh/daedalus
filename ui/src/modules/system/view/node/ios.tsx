import { Ago } from '../../../../components/ago'
import { Nothing, Wrong } from '../../../../components/device/kit'
import { State } from '../../../../components/device/overview'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { num } from '../../../../lib/format'
import { Facts, Subject, Subjects } from './facts'
import { Source } from './macos'
import { ReleaseList, ReleaseRow } from './releases'
import { lightOsName } from './shared'

/** The system a phone or tablet last said it runs, and what Apple has shipped since. */
export function NodeIosView({ d }: { d: NodeSystemData }) {
  const { node, ios: m } = d
  const system = lightOsName(node.os)
  const running = m?.current.version ?? d.status?.os_version ?? node.device?.osVersion ?? null
  if (m === null && running === null)
    return (
      <Nothing>
        {node.name} has not said which {system} it runs yet. It does the first time its app is open.
      </Nothing>
    )
  const read = m !== null && m.error === null
  const behind = m?.behind ?? 0
  const unlisted = m === null ? 0 : Math.max(0, behind - m.releases.length)
  return (
    <Subjects>
      <Subject
        title={system}
        aside={
          !read ? undefined : behind > 0 ? (
            <State dot={behind >= 3 ? 'bad' : 'warn'}>{num(behind)} newer</State>
          ) : (
            <State dot="ok">The newest</State>
          )
        }
      >
        {m?.error != null && <Wrong>{m.error}</Wrong>}
        {m === null && <Nothing>Apple’s list was not read.</Nothing>}
        <Facts
          rows={[
            { k: 'Runs', v: running },
            { k: 'Newest', v: m?.latest ?? null },
            { k: 'Build', v: m?.current.build ?? null },
            { k: 'Last read', v: node.device === null ? null : <Ago at={node.device.at} /> },
            {
              k: 'Apple’s list',
              v: m === null ? null : <Ago at={m.checkedAt} />,
              sub: m === null ? undefined : <Source url={m.source} />,
            },
          ]}
        />
      </Subject>
      {m !== null && m.releases.length > 0 && (
        <Subject title="Newer" note="Than the one it runs">
          <ReleaseList>
            {m.releases.map((r) => (
              <ReleaseRow key={r.version} r={r} label={system} bare={r.summary} />
            ))}
          </ReleaseList>
          {unlisted > 0 && (
            <Nothing>And {num(unlisted)} older, between these and the one it runs.</Nothing>
          )}
        </Subject>
      )}
    </Subjects>
  )
}
