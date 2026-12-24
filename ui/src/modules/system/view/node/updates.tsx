import { Ago } from '../../../../components/ago'
import { type LineRow, Nothing, Wrong } from '../../../../components/device/kit'
import { State } from '../../../../components/device/overview'
import { OutIcon } from '../../../../components/out-icon'
import type { Telemetry } from '../../../../host/controller/generated'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { bytes, num } from '../../../../lib/format'
import { Facts, Folded, Subject, Subjects } from './facts'

type Updates = Telemetry['updates']

/** "KB5062553" wherever Windows writes it → Microsoft's note on it. */
function kbLink(...texts: (string | null)[]): string | null {
  const m = texts.map((s) => s?.match(/KB(\d{6,8})/i)?.[1]).find((x) => x !== undefined)
  return m === undefined ? null : `https://support.microsoft.com/help/${m}`
}

const Title = ({ title, link }: { title: string; link: string | null }) =>
  link === null ? (
    title
  ) : (
    <a href={link} target="_blank" rel="noreferrer" className="text-foreground">
      {title}
      {/* Never alone on a line. */}
      <span className="whitespace-nowrap">
        {'\u2060\u00a0'}
        <OutIcon />
      </span>
    </a>
  )

/** Apple's own names for the lists it keeps against malware. */
const told = (title: string): string =>
  title
    .replace(/^XProtectPlistConfigData/, 'Known malware (XProtect)')
    .replace(/^XProtectPayloads/, 'Malware removal (XProtect)')
    .replace(/^Gatekeeper Compatibility Data/, 'Trusted apps (Gatekeeper)')

/** What Windows it is, what Windows Update holds for it and what went in lately. */
export function NodeUpdatesView({ d }: { d: NodeSystemData }) {
  const { status, telemetry: t } = d
  if (t === null || status === null) return null
  const u = t.updates
  // "25H2 (26200.9457)"
  const [, version = status.os_version, build] =
    /^(\S+)\s*(?:\(([^)]+)\))?/.exec(status.os_version) ?? []
  const last = u?.installed.find((x) => /cumulative|security update/i.test(x.title))
  return (
    <Subjects>
      <Subject title="Windows" note={status.os_name}>
        <Facts
          rows={[
            { k: 'Version', v: version },
            { k: 'Build', v: build ?? t.os.kernel },
            {
              k: 'First installed',
              v: t.os.installed_at === null ? null : <Ago at={t.os.installed_at} />,
            },
            {
              k: 'Last security update',
              v: last?.at == null ? null : <Ago at={last.at} />,
              sub: last?.title,
            },
          ]}
        />
      </Subject>
      <Waiting title="Windows Update" u={u} where="the computer" />
      <InstalledLately u={u} />
    </Subjects>
  )
}

/** What the system itself offers to install. */
export function Waiting({ title, u, where }: { title: string; u: Updates; where: string }) {
  const pending = u?.pending ?? []
  return (
    <Subject
      title={title}
      {...(u?.checked_at == null
        ? {}
        : {
            note: (
              <>
                Asked <Ago at={u.checked_at} />
              </>
            ),
          })}
      aside={
        u === null ? undefined : u.reboot_pending === true ? (
          <State dot="warn">Needs a restart</State>
        ) : pending.length > 0 ? (
          <State dot="warn">{num(pending.length)} waiting</State>
        ) : u.error === null ? (
          <State dot="ok">Nothing waiting</State>
        ) : undefined
      }
    >
      {u === null ? (
        <Nothing>Its first look has not ended yet.</Nothing>
      ) : u.error !== null && pending.length === 0 ? (
        <Wrong>It did not answer: {u.error}</Wrong>
      ) : pending.length === 0 ? (
        <Nothing>It has everything {title} offers.</Nothing>
      ) : (
        <>
          <Folded
            rows={pending.map((p, i): LineRow => {
              const says = [
                p.severity === null ? null : SEVERITY[p.severity.toLowerCase()],
                p.restart === null ? null : p.restart ? 'restarts it' : 'no restart',
              ].filter((x) => x != null)
              return {
                id: `${p.id ?? p.title}${String(i)}`,
                k: <Title title={p.title} link={kbLink(p.id, p.title)} />,
                v: p.size_bytes === null ? null : bytes(p.size_bytes),
                sub:
                  says.length === 0
                    ? undefined
                    : says.join(', ').replace(/^./, (x) => x.toUpperCase()),
              }
            })}
          />
          <Nothing>They are installed at {where}.</Nothing>
        </>
      )}
    </Subject>
  )
}

const SEVERITY: Record<string, string> = {
  critical: 'critical for its safety',
  important: 'important for its safety',
  moderate: 'good for its safety',
  recommended: 'recommended',
}

export function InstalledLately({ u }: { u: Updates }) {
  return (
    <Subject title="Installed lately">
      {u === null || u.installed.length === 0 ? (
        <Nothing>{u === null ? 'Not read yet.' : 'Nothing on record.'}</Nothing>
      ) : (
        <Folded
          rows={u.installed.map((x, i) => ({
            id: `${x.title}${String(i)}`,
            k: <Title title={told(x.title)} link={kbLink(x.title)} />,
            v: x.at === null ? null : <Ago at={x.at} />,
          }))}
        />
      )}
    </Subject>
  )
}
