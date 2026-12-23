import { Ago } from '../../../../components/ago'
import { Board, BoardGrid, Chip } from '../../../../components/viz'
import { lightKind } from '../../../../lib/agent/light'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { DASH, num } from '../../../../lib/format'
import type { Tone } from '../../../../lib/tone'
import { Facts, Measures } from './facts'
import { ReleaseRow } from './macos-boards'
import { CAPTION, EMPTY, LIST, lightOsName, MONO, NOTE } from './shared'

/* ── iOS / iPadOS ─────────────────────────────────────────────────────── */

/** The system a phone or tablet last said it runs, and what Apple has shipped since. */
export function NodeIosView({ d }: { d: NodeSystemData }) {
  const { node } = d
  const m = d.ios
  const system = lightOsName(node.os)
  const kind = lightKind(node.os)
  const running = m?.current.version ?? d.status?.os_version ?? node.device?.osVersion ?? null

  if (m === null && running === null) {
    return (
      <p className={EMPTY}>
        {node.name} has not said which {system} it runs yet. It does the first time its app is open.
      </p>
    )
  }

  const failed = m === null || m.error !== null
  const behind = m?.behind ?? 0
  const newest = m?.releases[0] ?? null
  const verdict: { tone: Tone; label: string } = failed
    ? { tone: 'muted', label: 'not checked' }
    : behind === 0
      ? { tone: 'ok', label: 'newest' }
      : { tone: behind >= 3 ? 'bad' : 'warn', label: `${num(behind)} behind` }
  const unlisted = m === null ? 0 : Math.max(0, behind - m.releases.length)

  return (
    <BoardGrid>
      <Board
        title={`This ${kind} runs`}
        span={4}
        aside={<Chip tone={verdict.tone}>{verdict.label}</Chip>}
      >
        <Facts
          rows={[
            { k: system, v: <span className={MONO}>{running ?? DASH}</span> },
            { k: 'Build', v: <span className={MONO}>{m?.current.build ?? DASH}</span> },
            {
              k: 'Model',
              v:
                node.device?.model == null ? (
                  DASH
                ) : (
                  <span className={MONO}>{node.device.model}</span>
                ),
            },
            { k: 'App', v: <span className={MONO}>{node.agentVersion}</span> },
            {
              k: 'Said',
              v: node.device === null ? DASH : <Ago at={node.device.at} />,
            },
          ]}
        />
      </Board>

      <Board
        title="Apple ships"
        span={8}
        aside={
          m !== null && (
            <span className={NOTE}>
              read <Ago at={m.checkedAt} />
            </span>
          )
        }
      >
        <Measures
          items={[
            { k: 'Newest', v: m?.latest ?? DASH },
            {
              k: 'Published',
              v: newest === null || newest.date === null ? DASH : <Ago at={newest.date} />,
            },
            { k: 'Behind', v: failed ? DASH : num(behind) },
          ]}
        />
        <p className={CAPTION}>
          {m === null
            ? 'Apple’s list was not read.'
            : m.error !== null
              ? m.error
              : `From Apple’s own list of every ${system}.`}
        </p>
      </Board>

      <Board
        title={
          failed ? 'Since this version' : behind === 0 ? 'Nothing newer' : `${num(behind)} newer`
        }
        span={12}
        aside={
          m !== null && (
            <span className={`${NOTE} ${MONO}`}>{m.source.replace(/^https?:\/\//, '')}</span>
          )
        }
      >
        {m === null || m.error !== null ? (
          <p className={EMPTY}>{m?.error ?? 'Not read.'}</p>
        ) : m.releases.length === 0 ? (
          <p className={EMPTY}>
            {m.current.version} is the newest {system}.
          </p>
        ) : (
          <ul className={LIST}>
            {m.releases.map((r) => (
              <ReleaseRow key={r.version} r={r} label={system} major={false} bare={r.summary} />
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
