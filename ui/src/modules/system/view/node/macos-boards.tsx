import { Ago } from '../../../../components/ago'
import { OutIcon } from '../../../../components/out-icon'
import { Board, Chip } from '../../../../components/viz'
import { cn } from '../../../../lib/cn'
import type { MacRelease } from '../../../../lib/dashboard/macos-releases'
import { bytes, DASH, num } from '../../../../lib/format'
import { Facts, Measures } from './facts'
import type { NodeMacosFacts } from './macos'
import { CAPTION, EMPTY, LIST, MONO, NOTE, ROW, ROW_MAIN, ROW_SIDE } from './shared'

export function ThisMacRunsBoard({ f }: { f: NodeMacosFacts }) {
  const { status, t, m, verdict, lastInstalled } = f
  return (
    <Board title="This Mac runs" span={4} aside={<Chip tone={verdict.tone}>{verdict.label}</Chip>}>
      <Facts
        rows={[
          {
            k: 'macOS',
            v: (
              <>
                {m?.running.name !== null && m?.running.name !== undefined
                  ? `${m.running.name} `
                  : ''}
                <span className={MONO}>{m?.running.version ?? status.os_version}</span>
              </>
            ),
          },
          {
            k: 'Build',
            v: <span className={MONO}>{m?.running.build ?? t.os.build ?? DASH}</span>,
          },
          {
            k: 'Darwin',
            v: t.os.kernel === null ? DASH : <span className={MONO}>{t.os.kernel}</span>,
          },
          {
            k: 'Firmware',
            v:
              t.machine.bios_version === null ? (
                DASH
              ) : (
                <span className={MONO}>{t.machine.bios_version}</span>
              ),
          },
          {
            k: 'Installed',
            v: t.os.installed_at === null ? DASH : <Ago at={t.os.installed_at} />,
          },
          {
            k: 'Last update',
            v:
              lastInstalled === null ? (
                DASH
              ) : lastInstalled.at === null ? (
                lastInstalled.title
              ) : (
                <>
                  {lastInstalled.title.replace(/^macOS\s+/, '')}, <Ago at={lastInstalled.at} />
                </>
              ),
          },
        ]}
      />
    </Board>
  )
}

export function AppleShipsBoard({ f }: { f: NodeMacosFacts }) {
  const { m, newest, behind } = f
  return (
    <Board
      title="Apple ships"
      span={8}
      aside={
        m?.checkedAt !== undefined && m !== null ? (
          <span className={NOTE}>read {<Ago at={m.checkedAt} />}</span>
        ) : undefined
      }
    >
      <Measures
        items={[
          { k: 'Newest', v: newest?.version ?? (m === null ? DASH : m.running.version) },
          {
            k: 'Published',
            v: newest?.date === null || newest === null ? DASH : <Ago at={newest.date} />,
          },
          { k: 'Behind', v: m === null ? DASH : num(behind) },
          {
            k: 'Next major',
            v: m?.next === null || m === null ? DASH : `${m.next.name} ${m.next.version}`,
          },
        ]}
      />
      <p className={CAPTION}>
        {m === null ? (
          'Apple’s list was not read.'
        ) : m.error !== null ? (
          m.error
        ) : (
          <>
            From Apple’s own list.
            {m.next !== null &&
              ` ${m.running.name ?? 'This one'} is still patched for two years after ${m.next.name}.`}
          </>
        )}
      </p>
    </Board>
  )
}

export function Panel({ f }: { f: NodeMacosFacts }) {
  const { m, behind } = f
  return (
    <Board
      title={
        m === null || m.error !== null
          ? 'Since this version'
          : behind === 0 && m.next === null
            ? 'Nothing newer'
            : `${num(behind + (m.next === null ? 0 : 1))} newer`
      }
      span={12}
      aside={
        m === null ? undefined : (
          <span className={`${NOTE} ${MONO}`}>{m.source.replace(/^https?:\/\//, '')}</span>
        )
      }
    >
      {m === null || m.error !== null ? (
        <p className={EMPTY}>{m?.error ?? 'Not read.'}</p>
      ) : behind === 0 && m.next === null ? (
        <p className={EMPTY}>{m.running.version} is the newest macOS.</p>
      ) : (
        <ul className={LIST}>
          {[...(m.next === null ? [] : [m.next]), ...m.line].map((r) => (
            <ReleaseRow
              key={r.version}
              r={r}
              label={`macOS ${r.name}`}
              major={r === m.next}
              bare={r.securityNote}
            />
          ))}
        </ul>
      )}
    </Board>
  )
}

export function Panel2({ f }: { f: NodeMacosFacts }) {
  const { u, pending, behind } = f
  return (
    <Board
      title={
        u === null
          ? 'Software Update offers'
          : pending.length === 0
            ? 'Software Update offers nothing'
            : `Software Update offers ${num(pending.length)}`
      }
      span={6}
      aside={
        u === null ? undefined : u.reboot_pending === true ? (
          <Chip tone="warn">restart owed</Chip>
        ) : pending.length === 0 && u.error === null ? (
          <Chip tone="ok">nothing pending</Chip>
        ) : undefined
      }
    >
      {u === null ? (
        <p className={EMPTY}>The first search is not done yet.</p>
      ) : u.error !== null && pending.length === 0 ? (
        <p className={`${EMPTY} text-warning-ink`}>The search did not answer: {u.error}</p>
      ) : pending.length === 0 ? (
        <p className={EMPTY}>
          Software Update has nothing for this Mac
          {behind > 0 ? ', which means its own scan is behind Apple’s table' : ''}.
        </p>
      ) : (
        <ul className={LIST}>
          {pending.map((p, i) => (
            <li key={`${p.id ?? p.title}-${String(i)}`} className={`${ROW} flex-wrap`}>
              {p.severity !== null && <Chip tone="warn">{p.severity}</Chip>}
              <span className={ROW_MAIN}>{p.title}</span>
              <span className={ROW_SIDE}>
                {[
                  p.size_bytes === null ? null : bytes(p.size_bytes),
                  p.restart === null ? null : p.restart ? 'restarts' : 'no restart',
                ]
                  .filter((x) => x !== null)
                  .join(', ')}
              </span>
            </li>
          ))}
        </ul>
      )}
      <p className={CAPTION}>
        {u !== null && u.checked_at !== null && (
          <>
            Asked <Ago at={u.checked_at} />.{' '}
          </>
        )}
        Install it on the Mac.
      </p>
    </Board>
  )
}

export function InstalledLatelyBoard({ f }: { f: NodeMacosFacts }) {
  const { u } = f
  return (
    <Board
      title="Installed lately"
      span={6}
      aside={u !== null && <span className={NOTE}>{num(u.installed.length)} newest</span>}
    >
      {u === null ? (
        <p className={EMPTY}>Not read yet.</p>
      ) : u.installed.length === 0 ? (
        <p className={EMPTY}>Nothing on record.</p>
      ) : (
        <ul className={LIST}>
          {u.installed.map((x, i) => (
            <li key={`${x.title}-${String(i)}`} className={ROW}>
              <span className={ROW_MAIN}>{x.title}</span>
              <span className={ROW_SIDE}>{x.at === null ? DASH : <Ago at={x.at} />}</span>
            </li>
          ))}
        </ul>
      )}
    </Board>
  )
}

const SHOW_SECTIONS = 6
const SHOW_ITEMS = 2

/** What a release row reads, whichever of Apple's systems the release is for. */
type AppleRelease = Pick<
  MacRelease,
  'version' | 'build' | 'date' | 'cves' | 'notes' | 'notesUrl' | 'securityUrl'
>

/**
 * One release Apple has shipped past the running one: a Mac's here, a phone's
 * or tablet's on its own tab (./ios.tsx). `label` names the system ("macOS
 * Tahoe", "iOS"); `bare` is what to say where Apple published no notes.
 */
export function ReleaseRow({
  r,
  label,
  major,
  bare,
}: {
  r: AppleRelease
  label: string
  major: boolean
  bare: string | null
}) {
  const sections = r.notes.slice(0, SHOW_SECTIONS)
  const more = r.notes.length - sections.length
  return (
    <li className={`${ROW} flex-wrap`}>
      <div className={`${ROW_MAIN} flex min-w-0 flex-col gap-1 whitespace-normal`}>
        <span className="flex flex-wrap items-center gap-2">
          <span>
            {label} <span className={MONO}>{r.version}</span>
          </span>
          {major && <Chip tone="info">next major</Chip>}
          {!major && <Chip tone="warn">newer</Chip>}
          {r.build !== null && <span className={`${NOTE} ${MONO}`}>{r.build}</span>}
          <span className={NOTE}>{r.date === null ? DASH : <Ago at={r.date} />}</span>
          {r.cves !== null && r.cves > 0 && (
            <Chip tone={r.cves >= 20 ? 'bad' : 'warn'}>
              {num(r.cves)} {r.cves === 1 ? 'CVE' : 'CVEs'}
            </Chip>
          )}
          {r.cves === 0 && <Chip tone="muted">no CVEs</Chip>}
        </span>
        {sections.length === 0 ? (
          <span className={NOTE}>
            {bare ?? 'Apple published no developer notes for this version'}
          </span>
        ) : (
          <details className="text-ui font-normal text-muted-foreground">
            <summary className="cursor-pointer py-1 hover:text-foreground max-rail:py-3">
              What changed
            </summary>
            {sections.map((s) => (
              <p key={`${s.area}/${s.kind}`} className="m-0 mt-1.5">
                <span className="font-semibold text-foreground">
                  {s.area}
                  {s.kind !== 'Notes' && `, ${s.kind.toLowerCase()}`}:
                </span>{' '}
                {s.items.slice(0, SHOW_ITEMS).join(' ')}
                {s.items.length > SHOW_ITEMS && (
                  <span className={NOTE}> +{num(s.items.length - SHOW_ITEMS)}</span>
                )}
              </p>
            ))}
            {more > 0 && (
              <p className={cn(NOTE, 'm-0 mt-1.5')}>
                and {num(more)} more {more === 1 ? 'area' : 'areas'} in the full notes
              </p>
            )}
          </details>
        )}
      </div>
      <span className="flex flex-none gap-4 text-ui">
        {r.notesUrl !== null && (
          <a href={r.notesUrl} target="_blank" rel="noreferrer">
            Release notes <OutIcon />
          </a>
        )}
        {r.securityUrl !== null && (
          <a href={r.securityUrl} target="_blank" rel="noreferrer">
            Security content <OutIcon />
          </a>
        )}
      </span>
    </li>
  )
}
