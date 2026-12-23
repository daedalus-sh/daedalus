import type { SettingKey } from '../../host/controller/generated'
import type { Dashboard } from '../../lib/client/computer'
import { bytes, DASH, duration, num, pct, rate } from '../../lib/format'
import { Ago, DAY_TIME, LocalTime } from '../ago'
import { Copy } from '../copy'
import { CAPTION, EMPTY, LIST, MONO, ROW, ROW_MAIN, ROW_SIDE } from '../tokens'
import { Button } from '../ui/button'
import { Switch } from '../ui/switch'
import { Board, BoardGrid, Chip, Facts, Stat, StatStrip, Trend } from '../viz'
import type { Here } from './use-computer'
import { linkWords, plain, tunnelWords } from './words'

const SWITCHES: { key: SettingKey; name: string; what: string }[] = [
  {
    key: 'awake_hold',
    name: 'Keep awake',
    what: 'Stops this computer from sleeping while the agent runs.',
  },
  {
    key: 'claude_remote_control',
    name: 'Claude Remote Control',
    what: 'Runs Claude so it can be driven from claude.ai and the phone.',
  },
  {
    key: 'santree',
    name: 'Santree sessions',
    what: 'Lets santree open terminal sessions on this computer.',
  },
]

export function Overview({ here, d }: { here: Here; d: Dashboard }) {
  const { status, traffic } = d
  // The last bucket is still filling.
  const now = traffic?.history.at(-2)
  const per = traffic?.bucket_secs ?? 1
  const memory = (d.service.memory_bytes ?? 0) + (here.c.app.usage.memory_bytes ?? 0)
  return (
    <>
      <StatStrip>
        <Stat
          label="Sending"
          value={rate(now && now.sent / per)}
          sub={bytes(traffic?.sent.bytes)}
        />
        <Stat
          label="Receiving"
          value={rate(now && now.received / per)}
          sub={bytes(traffic?.received.bytes)}
        />
        <Stat label="Agent CPU" value={pct(here.cpu, 1)} sub="Service and app" />
        <Stat label="Agent memory" value={bytes(memory)} sub="Service and app" />
        <Stat
          label="Running for"
          value={duration(status.uptime_secs)}
          sub={`Computer ${duration(status.os_uptime_secs)}`}
        />
      </StatStrip>
      <BoardGrid>
        <Switches here={here} d={d} />
        <Connection here={here} d={d} />
        <Board title="Traffic with the box" span={12} aside="last 10 minutes">
          <div className="grid gap-5 sm:grid-cols-2">
            {(['sent', 'received'] as const).map((way) => (
              <div key={way}>
                <p className={`${CAPTION} mb-1.5`}>{way === 'sent' ? 'Sent' : 'Received'}</p>
                <Trend
                  values={traffic?.history.map((b) => b[way]) ?? []}
                  empty="Nothing flows until this computer is connected."
                />
              </div>
            ))}
          </div>
          <ul className={LIST}>
            {(traffic?.kinds ?? []).map((k) => (
              <li key={k.kind + k.dir} className={ROW}>
                <span className={ROW_MAIN}>{plain(k.kind)}</span>
                <span className={ROW_SIDE}>
                  {k.dir === 'out' ? 'to the box' : 'from the box'} · {num(k.lines)} messages ·{' '}
                  {bytes(k.bytes)} · <Ago at={k.last_at} />
                </span>
              </li>
            ))}
          </ul>
        </Board>
      </BoardGrid>
    </>
  )
}

function Switches({ here, d }: { here: Here; d: Dashboard }) {
  const { settings, santree, hold_error } = d.status
  const { mayChange } = here.c
  return (
    <Board title="Switches">
      {SWITCHES.filter((s) => s.key !== 'santree' || santree !== null).map((s) => {
        const waits = settings.pending.find((p) => p.key === s.key)
        const failed = settings.failed.find((f) => f.key === s.key)
        const wrong =
          failed !== undefined
            ? `Not changed: ${failed.why}`
            : s.key === 'awake_hold'
              ? hold_error
              : null
        return (
          <div
            key={s.key}
            className="flex items-center gap-4 border-hairline border-t py-2.5 first:border-t-0"
          >
            <div className="min-w-0 flex-1">
              <p className="m-0 text-ui">{s.name}</p>
              <p className={wrong === null ? CAPTION : `${CAPTION} text-danger-ink`}>
                {wrong ??
                  (waits === undefined
                    ? s.what
                    : waits.via === 'box'
                      ? 'Waiting for the box to agree.'
                      : 'Being applied.')}
              </p>
            </div>
            <Switch
              aria-label={s.name}
              checked={waits?.want ?? settings[s.key]}
              disabled={!mayChange || here.busy || waits !== undefined}
              onCheckedChange={(value) => here.ask({ do: 'set', key: s.key, value })}
            />
          </div>
        )
      })}
      {!mayChange && (
        <p className={CAPTION}>
          {settings.operator === null
            ? 'You cannot change these on this computer.'
            : `Only ${settings.operator} can change these on this computer.`}
        </p>
      )}
    </Board>
  )
}

function Connection({ here, d }: { here: Here; d: Dashboard }) {
  const { c } = here
  const l = d.status.controller
  const { settings } = d.status
  const words = linkWords(c)
  const t = l?.tunnel ?? null
  const mono = (v: string | null | undefined) =>
    v == null ? (
      DASH
    ) : (
      <span className="inline-flex items-center gap-1">
        <span className={MONO}>{v}</span>
        <Copy text={v} />
      </span>
    )
  if (l === null)
    return (
      <Board title="Connection">
        <p className={EMPTY}>{words.title}</p>
      </Board>
    )
  return (
    <Board title="Connection">
      <Facts
        list
        rows={[
          { k: 'State', v: <Chip tone={words.tone}>{words.title}</Chip> },
          { k: 'Box', v: mono(l.address) },
          ...(l.found_via === null ? [] : [{ k: 'Found by', v: plain(l.found_via) }]),
          ...(l.since === null
            ? []
            : [{ k: 'Since', v: <LocalTime at={l.since} opts={DAY_TIME} /> }]),
          ...(l.error === null ? [] : [{ k: 'Last error', v: l.error }]),
          { k: 'This computer', v: mono(settings.node) },
          { k: 'Its key', v: mono(settings.fingerprint_short ?? settings.fingerprint) },
          { k: "The box's key", v: mono(l.controller_fingerprint) },
          ...(t === null
            ? []
            : [
                {
                  k: 'Tunnel',
                  v: <Chip tone={tunnelWords(t)[0]}>{t.error ?? tunnelWords(t)[1]}</Chip>,
                },
                { k: 'Its far end', v: mono(t.endpoint) },
                ...(t.resolved === null || t.resolved === t.endpoint
                  ? []
                  : [{ k: 'Resolved to', v: mono(t.resolved) }]),
                ...(t.address === null ? [] : [{ k: 'Its address', v: mono(t.address) }]),
                {
                  k: 'Last handshake',
                  v:
                    t.last_handshake_secs === null
                      ? DASH
                      : `${duration(t.last_handshake_secs)} ago`,
                },
                { k: 'Through it', v: `${bytes(t.rx_bytes)} in, ${bytes(t.tx_bytes)} out` },
              ]),
        ]}
      />
      {t === null && l.connected && c.platform !== 'windows' && (
        <Button
          size="sm"
          variant="outline"
          className="self-start"
          disabled={here.busy || !c.mayChange}
          onClick={() => here.ask({ do: 'tunnel' })}
        >
          Reach the box away from home
        </Button>
      )}
    </Board>
  )
}
