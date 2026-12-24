import { Ago } from '../../../../components/ago'
import { Nothing, Wrong } from '../../../../components/device/kit'
import { State } from '../../../../components/device/overview'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { num } from '../../../../lib/format'
import { Facts, Subject, Subjects } from './facts'
import { ReleaseList, ReleaseRow } from './releases'
import { InstalledLately, Waiting } from './updates'

/**
 * What macOS a Mac runs, what Apple has shipped since, and what its own Software Update
 * offers. Nothing here installs anything: that is done at the Mac.
 */
export function NodeMacosView({ d }: { d: NodeSystemData }) {
  const { status, telemetry: t, macos: m } = d
  if (t === null || status === null) return null
  const u = t.updates
  const read = m !== null && m.error === null
  const newer = read ? [...(m.next === null ? [] : [m.next]), ...m.line] : []
  const behind = m?.line.length ?? 0
  // The history also holds XProtect and Safari; the system's own line is what dates the Mac.
  const last = u?.installed.find((x) => /^macOS/i.test(x.title)) ?? null
  const version = m?.running.version ?? status.os_version.replace(/ \(.*/, '')
  return (
    <Subjects>
      <Subject
        title="macOS"
        {...(m?.running.name == null ? {} : { note: m.running.name })}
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
            { k: 'Runs', v: version },
            { k: 'Newest', v: m === null ? null : (m.line[0]?.version ?? m.running.version) },
            { k: 'Build', v: m?.running.build ?? t.os.build },
            {
              k: 'First installed',
              v: t.os.installed_at === null ? null : <Ago at={t.os.installed_at} />,
            },
            {
              k: 'Last updated',
              v: last?.at == null ? null : <Ago at={last.at} />,
              sub: last?.title,
            },
            {
              k: 'Apple’s list',
              v: m === null ? null : <Ago at={m.checkedAt} />,
              sub: m === null ? undefined : <Source url={m.source} />,
            },
          ]}
        />
      </Subject>
      {newer.length > 0 && m !== null && (
        <Subject title="Newer" note="Than the one it runs">
          <ReleaseList>
            {newer.map((r) => (
              <ReleaseRow
                key={r.version}
                r={r}
                label={`macOS ${r.name}`}
                major={r === m.next}
                bare={r.securityNote}
              />
            ))}
          </ReleaseList>
          {m.next !== null && (
            <Nothing>
              {m.running.name ?? 'This one'} is still kept safe for two years after {m.next.name}.
            </Nothing>
          )}
        </Subject>
      )}
      <Waiting title="Software Update" u={u} where="the Mac" />
      <InstalledLately u={u} />
    </Subjects>
  )
}

/** Where a list was read, as a link to it. */
export const Source = ({ url }: { url: string }) => (
  <a href={url} target="_blank" rel="noreferrer" className="text-muted-foreground">
    {url.replace(/^https?:\/\//, '')}
  </a>
)
