// The Remote control board: what the server is, what it holds, and its restart.

import type { ClaudeData } from '../../lib/dashboard/claude'
import { bytes, DASH, duration, num, text } from '../../lib/format'
import { FOOT, MONO, NOTE, ROW_SIDE } from '../tokens'
import { Board, Chip, Facts, type Tone } from '../viz'
import { RestartServerControl } from './controls/restart-server'

/** `fable[1m]`: the model, and how much it holds. */
const modelOf = (m: string | null): string =>
  text(m)
    .replace(/^[a-z]/, (c) => c.toUpperCase())
    .replace('[1m]', ', with room for a million tokens')

export function RemoteControlBoard({
  data,
  live,
}: {
  data: ClaudeData
  /** Sessions connected right now. */
  live: number
}) {
  const { facts } = data
  const envId = facts.remote.environment_id
  return (
    <Board
      title="Remote control"
      span={12}
      aside={
        <span className={NOTE}>
          {facts.remote.spawn_mode?.startsWith('same-dir')
            ? 'Every session in this folder'
            : facts.remote.spawn_mode}
        </span>
      }
    >
      <div>
        <Facts
          list
          rows={[
            { k: 'Server', v: <ServerState data={data} /> },
            {
              k: 'Environment',
              v:
                envId === null ? (
                  <span className="text-muted-foreground">None yet</span>
                ) : (
                  <span className={MONO}>{envId}</span>
                ),
            },
            { k: 'Default model', v: modelOf(facts.settings.model) },
            {
              k: 'Effort',
              v: <span className="capitalize">{text(facts.settings.effort_level)}</span>,
            },
            {
              k: 'Memory',
              v: bytes(facts.server.memoryBytes),
            },
            {
              k: 'Processor time',
              v: facts.server.cpuNsec === null ? DASH : duration(facts.server.cpuNsec / 1e9),
            },
          ]}
        />
      </div>
      <p className={FOOT}>
        The environment id is what a phone connects to, and it is minted per server start — the link
        in the header carries it, so a restart changes the link and the old one stops resolving.
        Spawn mode <span className={MONO}>same-dir</span> means a session started from claude.ai
        lands in the configuration checkout, with the permission matrix and{' '}
        <span className={MONO}>bash-guard.sh</span> in force exactly as they are on the console.
        Memory and CPU are the whole unit including every session under it, which is why they are
        large.
      </p>
      <RestartServerControl live={live} reporting={data.reporting} />
    </Board>
  )
}

const STATE_TONE: Record<string, Tone> = {
  running: 'ok',
  starting: 'warn',
  waiting: 'warn',
  'not-run': 'muted',
  'no-report': 'muted',
  off: 'muted',
}

function ServerState({ data }: { data: ClaudeData }) {
  const { state, detail, restarts } = data.facts.server
  return (
    <>
      {/* Running is the norm and reads as a word; any other state is a chip. */}
      {state === 'running' ? 'Running' : <Chip tone={STATE_TONE[state] ?? 'bad'}>{state}</Chip>}
      {/* With no report the notice at the top already says why. */}
      {data.reporting && detail !== null && <span className={ROW_SIDE}>{detail}</span>}
      {restarts !== null && restarts > 0 && (
        <span className={ROW_SIDE}>
          {num(restarts)} restart{restarts === 1 ? '' : 's'}
        </span>
      )}
    </>
  )
}
