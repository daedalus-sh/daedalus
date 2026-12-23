import type { ReactNode } from 'react'
import type { RunnerRun } from '../../host/controller/generated'
import type { Dashboard } from '../../lib/client/computer'
import { bytes, DASH, num, pct } from '../../lib/format'
import { Ago } from '../ago'
import { CAPTION, EMPTY, LIST, MONO, ROW, ROW_MAIN, ROW_SIDE } from '../tokens'
import { Button } from '../ui/button'
import { Board, BoardGrid, Chip, Facts, Trend } from '../viz'
import type { Here } from './use-computer'
import { CLAUDE, gameWords, plain, RUN } from './words'

/** What runs on this computer for the box: Claude, jobs, games, models. */
export function Work({ here, d }: { here: Here; d: Dashboard }) {
  return (
    <BoardGrid>
      <Claude here={here} d={d} />
      <Games d={d} />
      <Runners d={d} />
      <Models d={d} />
    </BoardGrid>
  )
}

const mono = (v: ReactNode) => (v == null ? DASH : <span className={MONO}>{v}</span>)

function Claude({ here, d }: { here: Here; d: Dashboard }) {
  const { status } = d
  const c = status.claude
  const [tone, state] = CLAUDE[c?.state ?? 'off']
  const asked = status.claude_restart_requested
    ? 'A restart was asked for.'
    : status.claude_update_requested
      ? 'An update was asked for.'
      : null
  return (
    <Board title="Claude" aside={<Chip tone={tone}>{state}</Chip>}>
      {c === null ? (
        <p className={EMPTY}>Turn on Claude Remote Control to run it here.</p>
      ) : (
        <>
          {c.detail !== null && <p className={CAPTION}>{c.detail}</p>}
          <Facts
            list
            rows={[
              { k: 'Signed in', v: c.signed_in ? 'Yes' : 'No' },
              { k: 'Sessions', v: num(c.sessions) },
              { k: 'Started', v: <Ago at={c.started_at} /> },
              { k: 'Claude Code', v: mono(c.cli_version) },
              { k: 'Remote Control', v: mono(c.server_version) },
              { k: 'Folder', v: mono(status.policy.claude_workdir) },
            ]}
          />
        </>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <Button
          size="sm"
          variant="outline"
          disabled={here.busy || c === null}
          onClick={() => here.ask({ do: 'restart_claude' })}
        >
          Restart
        </Button>
        <Button
          size="sm"
          variant="outline"
          disabled={here.busy || c === null}
          onClick={() => here.ask({ do: 'update_claude' })}
        >
          Update
        </Button>
        <Button size="sm" variant="ghost" onClick={() => here.ask({ do: 'open_claude_log' })}>
          Open its log
        </Button>
        {asked !== null && <span className={CAPTION}>{asked}</span>}
      </div>
    </Board>
  )
}

function Games({ d }: { d: Dashboard }) {
  const sent = d.traffic?.history.map((b) => b.games) ?? []
  return (
    <Board title="Games">
      <ul className={LIST}>
        {Object.entries(d.games).map(([id, g]) => {
          const [tone, state] = gameWords(g)
          return (
            <li key={id} className={ROW}>
              <span className={ROW_MAIN}>{g.name}</span>
              <span className={ROW_SIDE}>
                {g.detail}
                {g.running && g.since !== null && (
                  <>
                    {g.detail !== null && ' · '}since <Ago at={g.since} />
                  </>
                )}
              </span>
              <Chip tone={tone}>{state}</Chip>
            </li>
          )
        })}
      </ul>
      {sent.some((v) => v > 0) && (
        <div>
          <p className={`${CAPTION} mb-1.5`}>Sent to the box, last 10 minutes</p>
          <Trend values={sent} />
        </div>
      )}
    </Board>
  )
}

const live = (r: RunnerRun) => r.phase === 'running' || r.phase === 'preparing'

function Runners({ d }: { d: Dashboard }) {
  const r = d.status.runners
  if (r === null || !r.enabled)
    return (
      <Board title="Runners" aside={<Chip>Off</Chip>}>
        <p className={EMPTY}>Turned on from this computer's page in Daedalus.</p>
      </Board>
    )
  const wrong = r.release === 'failed' ? r.release_message : r.blocked
  return (
    <Board title="Runners" aside={`${num(r.runs.filter(live).length)} of ${num(r.slots)} running`}>
      {wrong !== null && <p className={`${CAPTION} text-danger-ink`}>{wrong}</p>}
      {r.runs.length === 0 ? (
        <p className={EMPTY}>No jobs yet. GitHub hands them to this computer.</p>
      ) : (
        <ul className={LIST}>
          {[...r.runs].reverse().map((run) => (
            <li key={run.name + run.started_at} className={`${ROW} flex-wrap`}>
              <span className={ROW_MAIN}>{run.job ?? run.name}</span>
              <Chip tone={RUN[run.phase][0]}>{RUN[run.phase][1]}</Chip>
              <span className="w-full text-note text-muted-foreground">
                {run.repo} ·{' '}
                {live(run) ? (
                  `${run.step ?? 'starting'} · ${pct(run.cpu_percent)} · ${bytes(run.memory_bytes)}`
                ) : (
                  <>
                    <Ago at={run.ended_at} /> {run.message}
                  </>
                )}
              </span>
              {live(run) && run.log_tail.length > 0 && (
                <pre className="m-0 max-h-40 w-full overflow-auto rounded-lg bg-raised p-3 font-mono text-axis">
                  {run.log_tail.slice(-8).join('\n')}
                </pre>
              )}
            </li>
          ))}
        </ul>
      )}
    </Board>
  )
}

function Models({ d }: { d: Dashboard }) {
  const p = d.providers
  if (p === null)
    return (
      <Board title="Model server" aside={<Chip>None</Chip>}>
        <p className={EMPTY}>One can be installed here from Server › AI in Daedalus.</p>
      </Board>
    )
  const state = !p.running
    ? p.manual_off
      ? 'Turned off'
      : 'Stopped'
    : p.healthy
      ? 'Running'
      : 'Not healthy'
  const busy = p.lifecycle !== null && p.lifecycle.phase !== 'done' ? p.lifecycle : null
  return (
    <Board
      title={plain(p.kind)}
      aside={<Chip tone={!p.running ? 'muted' : p.healthy ? 'ok' : 'warn'}>{state}</Chip>}
    >
      {p.error !== null && <p className={`${CAPTION} text-danger-ink`}>{p.error}</p>}
      {busy !== null && (
        <p className={CAPTION}>
          {plain(busy.phase)}. {busy.message}
        </p>
      )}
      <Facts
        list
        rows={[
          { k: 'Version', v: mono(p.version) },
          { k: 'Port', v: mono(p.port) },
          ...(p.owner === null ? [] : [{ k: 'Runs as', v: mono(p.owner) }]),
          ...(p.startup === null ? [] : [{ k: 'Starts', v: plain(p.startup) }]),
          { k: 'Models', v: p.models === null ? DASH : `${num(p.models.length)} installed` },
          ...p.loaded.map((m) => ({ k: 'Loaded', v: mono(m.id) })),
          ...p.downloads.map((m) => ({ k: 'Downloading', v: `${m.model}, ${pct(m.percent)}` })),
        ]}
      />
      {p.no_user_session && (
        <p className={CAPTION}>Nobody is logged in here, so it cannot start.</p>
      )}
    </Board>
  )
}
