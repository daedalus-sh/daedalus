import { Ago } from '../../../../components/ago'
import { Code, Nothing } from '../../../../components/device/kit'
import { State } from '../../../../components/device/overview'
import type { Browser } from '../../../../host/controller/generated'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { num } from '../../../../lib/format'
import { Facts, Subject, Subjects } from './facts'

type Latest = NonNullable<NodeSystemData['browserLatest']>[number]

/** The Chromium browsers a computer has, against what their makers ship today. */
export function NodeBrowsersView({ d }: { d: NodeSystemData }) {
  const t = d.telemetry
  if (t === null) return null
  return (
    <Subjects>
      {t.browsers.length === 0 ? (
        <Subject title="Browsers">
          <Nothing>None of Chrome, Edge, Brave, Arc, Vivaldi, Opera or Chromium is here.</Nothing>
        </Subject>
      ) : (
        t.browsers.map((b) => (
          <One
            key={`${b.kind}-${b.channel ?? ''}`}
            b={b}
            latest={d.browserLatest?.find((l) => l.kind === b.kind) ?? null}
          />
        ))
      )}
    </Subjects>
  )
}

function One({ b, latest }: { b: Browser; latest: Latest | null }) {
  // An MSIX install (Arc on Windows) has no version resource, but its
  // package directory is named for the version: read it from the path.
  const version = b.version ?? b.path?.match(/_(\d+\.\d+\.\d+\.\d+)_/)?.[1] ?? null
  const newest = latest?.latest ?? null
  const behind = browserBehind(version, newest)
  const majors = behind === true && version !== null && newest !== null ? gap(version, newest) : 0
  return (
    <Subject
      title={b.name}
      note={
        b.default_browser
          ? `Links open here, ${b.running ? 'open now' : 'not open'}`
          : b.running
            ? 'Open now'
            : 'Not open'
      }
      aside={
        behind === null ? undefined : behind ? (
          <State dot="warn">An update waits</State>
        ) : (
          <State dot="ok">The newest</State>
        )
      }
    >
      <Facts
        rows={[
          { k: 'Runs', v: version },
          {
            k: 'Newest',
            v: newest ?? latest?.error ?? null,
            sub: !behind
              ? undefined
              : `${
                  majors > 0
                    ? `${num(majors)} big ${majors === 1 ? 'release' : 'releases'} ahead, about ${num(majors * 4)} weeks of fixes.`
                    : 'A small step ahead.'
                } ${b.running ? 'Quit it and open it again to get there.' : 'It goes in when it is opened.'}`,
          },
          {
            k: 'Published',
            v: latest?.publishedAt == null ? null : <Ago at={latest.publishedAt} />,
          },
          {
            k: 'Kind',
            v:
              b.channel === null || b.channel === 'stable'
                ? 'For everyone'
                : `Early (${b.channel})`,
          },
          { k: 'Is in', v: <Code>{b.path}</Code> },
        ]}
      />
    </Subject>
  )
}

/** How many Chromium majors separate two versions ("152.0.…" → "154.0.…" is 2). */
function gap(installed: string, latest: string): number {
  const a = Number(installed.split('.')[0])
  const b = Number(latest.split('.')[0])
  return Number.isNaN(a) || Number.isNaN(b) ? 0 : Math.max(0, b - a)
}

/** Whether the maker ships a newer one: four numbers each, Brave's own the same way. Null when either is missing. */
function browserBehind(installed: string | null, latest: string | null): boolean | null {
  if (installed === null || latest === null) return null
  const a = installed.split('.').map(Number)
  const b = latest.split('.').map(Number)
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    const x = a[i] ?? 0
    const y = b[i] ?? 0
    if (Number.isNaN(x) || Number.isNaN(y)) return null
    if (x !== y) return x < y
  }
  return false
}
