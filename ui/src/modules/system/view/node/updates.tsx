import { Ago } from '../../../../components/ago'
import { OutIcon } from '../../../../components/out-icon'
import { Board, BoardGrid, Chip } from '../../../../components/viz'
import { cn } from '../../../../lib/cn'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { bytes, DASH, num } from '../../../../lib/format'
import type { Tone } from '../../../../lib/tone'
import { Facts } from './facts'
import { CAPTION, EMPTY, LIST, MONO, NOTE, ROW, ROW_MAIN, ROW_SIDE } from './shared'

/* ── Updates ──────────────────────────────────────────────────────────── */

function severityTone(s: string | null): Tone {
  switch (s) {
    case 'critical':
    case 'important':
      return 'bad'
    case 'moderate':
    case 'recommended':
      return 'warn'
    default:
      return 'muted'
  }
}

/** "KB5062553" wherever Windows writes it → Microsoft's note on it. */
function kbLink(s: string | null): string | null {
  const m = s?.match(/KB(\d{6,8})/i)
  return m === null || m === undefined ? null : `https://support.microsoft.com/help/${m[1]}`
}

/** "25H2 (26200.9457)" → { release: "25H2", build: "26200.9457" }. */
function windowsVersion(v: string): { release: string; build: string | null } {
  const m = v.match(/^(\S+)\s*(?:\(([^)]+)\))?/)
  return m === null ? { release: v, build: null } : { release: m[1] ?? v, build: m[2] ?? null }
}

/** What Windows it is, what Windows Update holds for it and what went in lately. Installing is done at the computer. */
export function NodeUpdatesView({ d }: { d: NodeSystemData }) {
  const f = nodeUpdatesFacts({ d })
  if (f === null) return null

  return (
    <BoardGrid>
      <WindowsBoard f={f} />

      <Panel f={f} />

      <InstalledLatelyBoard f={f} />
    </BoardGrid>
  )
}

/** What the page's boards read. */
function nodeUpdatesFacts({ d }: { d: NodeSystemData }) {
  const { status } = d
  const t = d.telemetry
  if (t === null || status === null) return null
  const u = t.updates
  const pending = u?.pending ?? []
  const wv = windowsVersion(status.os_version)
  const lastCumulative = u?.installed.find((x) => /cumulative|security update/i.test(x.title))
  return { status, t, u, pending, wv, lastCumulative }
}

type NodeUpdatesFacts = NonNullable<ReturnType<typeof nodeUpdatesFacts>>

function WindowsBoard({ f }: { f: NodeUpdatesFacts }) {
  const { status, t, u, pending, wv, lastCumulative } = f
  return (
    <Board
      title="Windows"
      span={4}
      aside={
        u === null ? undefined : u.reboot_pending === true ? (
          <Chip tone="warn">restart owed</Chip>
        ) : pending.length === 0 && u.error === null ? (
          <Chip tone="ok">up to date</Chip>
        ) : pending.length > 0 ? (
          <Chip tone="warn">{num(pending.length)} pending</Chip>
        ) : undefined
      }
    >
      <Facts
        rows={[
          { k: 'Edition', v: status.os_name },
          { k: 'Release', v: <span className={MONO}>{wv.release}</span> },
          {
            k: 'Build',
            v: <span className={MONO}>{wv.build ?? t.os.kernel ?? DASH}</span>,
          },
          {
            k: 'Installed',
            v: t.os.installed_at === null ? DASH : <Ago at={t.os.installed_at} />,
          },
          {
            k: 'Last patch',
            v:
              lastCumulative === undefined ? (
                DASH
              ) : lastCumulative.at === null ? (
                lastCumulative.title
              ) : (
                <Ago at={lastCumulative.at} />
              ),
          },
        ]}
      />
    </Board>
  )
}

function Panel({ f }: { f: NodeUpdatesFacts }) {
  const { u, pending } = f
  return (
    <Board
      title={
        u === null
          ? 'Windows Update'
          : u.error !== null && pending.length === 0
            ? 'Windows Update'
            : pending.length === 0
              ? 'Nothing pending'
              : `${num(pending.length)} pending`
      }
      span={8}
      aside={
        u === null ? undefined : u.reboot_pending === true ? (
          <Chip tone="warn">restart owed</Chip>
        ) : pending.length === 0 && u.error === null ? (
          <Chip tone="ok">up to date</Chip>
        ) : undefined
      }
    >
      {u === null ? (
        <p className={EMPTY}>The first search is not done yet.</p>
      ) : u.error !== null && pending.length === 0 ? (
        <p className={cn(EMPTY, 'text-warning-ink')}>The search did not answer: {u.error}</p>
      ) : pending.length === 0 ? (
        <p className={EMPTY}>Windows Update has nothing to offer.</p>
      ) : (
        <ul className={LIST}>
          {pending.map((p, i) => {
            const link = kbLink(p.id) ?? kbLink(p.title)
            return (
              <li key={`${p.id ?? p.title}-${String(i)}`} className={`${ROW} flex-wrap`}>
                {p.severity !== null && <Chip tone={severityTone(p.severity)}>{p.severity}</Chip>}
                <span className={ROW_MAIN}>{p.title}</span>
                <span className={ROW_SIDE}>
                  {p.id !== null && p.id !== p.title && (
                    <>
                      {link === null ? (
                        <span className={MONO}>{p.id}</span>
                      ) : (
                        <a href={link} target="_blank" rel="noreferrer" className={MONO}>
                          {p.id} <OutIcon />
                        </a>
                      )}
                      {', '}
                    </>
                  )}
                  {[
                    p.size_bytes === null ? null : bytes(p.size_bytes),
                    p.restart === null ? null : p.restart ? 'restarts' : 'no restart',
                  ]
                    .filter((x) => x !== null)
                    .join(', ')}
                </span>
              </li>
            )
          })}
        </ul>
      )}
      <p className={CAPTION}>
        {u !== null && u.checked_at !== null && (
          <>
            Asked <Ago at={u.checked_at} />.{' '}
          </>
        )}
        Install them on the computer.
      </p>
    </Board>
  )
}

function InstalledLatelyBoard({ f }: { f: NodeUpdatesFacts }) {
  const { u } = f
  return (
    <Board
      title="Installed lately"
      span={12}
      aside={u !== null && <span className={NOTE}>{num(u.installed.length)} newest</span>}
    >
      {u === null ? (
        <p className={EMPTY}>Not read yet.</p>
      ) : u.installed.length === 0 ? (
        <p className={EMPTY}>Nothing on record.</p>
      ) : (
        <ul className={LIST}>
          {u.installed.map((x, i) => {
            const link = kbLink(x.title)
            return (
              <li key={`${x.title}-${String(i)}`} className={ROW}>
                <span className={ROW_MAIN}>
                  {link === null ? (
                    x.title
                  ) : (
                    <a href={link} target="_blank" rel="noreferrer">
                      {x.title} <OutIcon />
                    </a>
                  )}
                </span>
                <span className={ROW_SIDE}>{x.at === null ? DASH : <Ago at={x.at} />}</span>
              </li>
            )
          })}
        </ul>
      )}
    </Board>
  )
}
