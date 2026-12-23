import { Ago } from '../../../../components/ago'
import { PART, PART_DETAIL, PART_ID, PART_NAME } from '../../../../components/part'
import { Board, BoardGrid, Chip } from '../../../../components/viz'
import type { Browser } from '../../../../host/controller/generated'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { DASH, num } from '../../../../lib/format'
import type { Tone } from '../../../../lib/tone'
import { Facts } from './facts'
import { CAPTION, EMPTY, MONO, NOTE } from './shared'

/* ── Chromium ─────────────────────────────────────────────────────────── */

/** The Chromium browsers a computer has, against what their makers ship today. */
export function NodeBrowsersView({ d }: { d: NodeSystemData }) {
  const t = d.telemetry
  if (t === null) return null
  const latest = new Map((d.browserLatest ?? []).map((l) => [l.kind, l]))

  return (
    <BoardGrid>
      {t.browsers.length === 0 ? (
        <Board title="Browsers" span={12}>
          <p className={EMPTY}>
            None of Chrome, Edge, Brave, Arc, Vivaldi, Opera or Chromium is installed.
          </p>
        </Board>
      ) : (
        t.browsers.map((b) => (
          <BrowserBoard
            key={`${b.kind}-${b.channel ?? ''}`}
            b={b}
            latest={latest.get(b.kind) ?? null}
            asked={d.browserLatest === null}
            os={d.node.os}
            span={t.browsers.length === 1 ? 12 : 6}
          />
        ))
      )}
    </BoardGrid>
  )
}

function BrowserBoard({
  b,
  latest,
  asked,
  os,
  span,
}: {
  b: Browser
  latest: { latest: string | null; publishedAt: string | null; error: string | null } | null
  asked: boolean
  os: string
  span: 6 | 12
}) {
  // An MSIX install (Arc on Windows) has no version resource, but its
  // package directory is named for the version: read it from the path.
  const version = b.version ?? b.path?.match(/_(\d+\.\d+\.\d+\.\d+)_/)?.[1] ?? null
  const behind = browserBehind(version, latest?.latest ?? null)
  const verdict: { tone: Tone; label: string } =
    latest === null
      ? { tone: 'muted', label: asked ? 'not checked' : 'no feed' }
      : latest.latest === null
        ? { tone: 'muted', label: 'feed silent' }
        : behind === null
          ? { tone: 'muted', label: 'unreadable' }
          : behind
            ? { tone: 'warn', label: 'behind' }
            : { tone: 'ok', label: 'current' }
  const stepsBehind =
    behind === true && version !== null && latest?.latest != null
      ? majorGap(version, latest.latest)
      : null

  return (
    <Board
      title={b.name}
      span={span}
      aside={
        <span className="flex items-center gap-2">
          {b.default_browser && <Chip tone="info">default</Chip>}
          <Chip tone={b.running ? 'ok' : 'muted'}>{b.running ? 'open' : 'closed'}</Chip>
        </span>
      }
    >
      <div className={PART}>
        <div className={PART_ID}>
          <strong className={PART_NAME}>
            <span className={MONO}>{version ?? DASH}</span>
          </strong>
          <span className={PART_DETAIL}>
            {b.channel ?? 'stable'} channel
            {b.kind === 'brave' && ', Brave’s own number'}
          </span>
        </div>
        <Chip tone={verdict.tone}>{verdict.label}</Chip>
      </div>
      <Facts
        rows={[
          {
            k: 'Installed',
            v: (
              <span className={MONO}>
                {version ?? DASH}
                {b.version === null && version !== null && (
                  <span className={NOTE}> from the package name</span>
                )}
              </span>
            ),
          },
          {
            k: 'Newest',
            v:
              latest?.latest == null ? (
                <span className={NOTE}>{latest?.error ?? DASH}</span>
              ) : (
                <span className={MONO}>{latest.latest}</span>
              ),
          },
          {
            k: 'Published',
            v: latest?.publishedAt == null ? DASH : <Ago at={latest.publishedAt} />,
          },
          {
            k: 'Installed at',
            v:
              b.path === null ? (
                <span className={NOTE}>comes with the next full report</span>
              ) : (
                <span className={MONO}>{b.path}</span>
              ),
          },
        ]}
      />
      <p className={CAPTION}>
        {behind === true && stepsBehind !== null && stepsBehind > 0 && (
          <>
            {num(stepsBehind)} major {stepsBehind === 1 ? 'release' : 'releases'} behind the
            vendor&rsquo;s current — Chromium ships a major every four weeks, so that is about{' '}
            {num(stepsBehind * 4)} weeks of fixes waiting for a relaunch.{' '}
          </>
        )}
        {behind === true && stepsBehind === 0 && (
          <>
            A minor step behind: the update is likely already downloaded and waiting for a relaunch.{' '}
          </>
        )}
        {behind === false && <>The version the vendor is shipping today. </>}
        {b.running
          ? os === 'macos'
            ? 'Open right now, so an update it has fetched waits until it is quit.'
            : 'Open right now, so an update it has fetched waits until it is closed.'
          : 'Not running.'}
        {b.default_browser && ' Links from other apps open here.'}
      </p>
    </Board>
  )
}

/** How many Chromium majors separate two versions ("152.0.…" → "154.0.…" is 2). */
function majorGap(installed: string, latest: string): number {
  const a = Number(installed.split('.')[0])
  const b = Number(latest.split('.')[0])
  return Number.isNaN(a) || Number.isNaN(b) ? 0 : Math.max(0, b - a)
}

/**
 * Whether the installed version is the vendor's current one. Chromium
 * versions compare as four numbers; Brave's own numbering compares the
 * same way. Null when either side is missing.
 */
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
