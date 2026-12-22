import { Link } from '@tanstack/react-router'
import type { MachinesData } from '../../lib/dashboard/machines'
import type { ModuleSwitch } from '../../lib/module-switch'
import { featurePatch, santreeConfirm } from '../../lib/modules/features'
import type { FeatureDef, FeatureMachine, Placement } from '../../lib/operation-types'
import { saveNodePolicyFn } from '../../server/nodes'
import { Ago } from '../ago'
import { CELL_QUIET } from '../table'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { Chip } from '../viz'
import { AliasRow } from './feature-aliases'
import { Histories } from './feature-histories'
import { Mono, NOTE, NOTE_SHOWN, SECTIONS, Section } from './shared'

// Settings › Features (wave 6.6.6). What each machine may offer: the fleet's
// default, this machine's override and what the machine refuses itself
// (local refusal wins, whatever the box asks); the box's own features as
// their modules stand; and each model alias: which machine the plan chooses,
// what the gateway routes to now, every offer with its last report, and when
// an Apply is what is missing. An override saves to the machine's policy at
// once, as on the Machines tab, and a reset gives the default back. An alias
// moves only when you assign it here: a second machine offering the same
// model is shown, never served, and a machine that comes back after a move
// stays unassigned.

const ROW = 'flex flex-col gap-2 border-hairline border-b px-5 py-4 last:border-b-0'

function FeatureCell({
  feature,
  machine,
  acknowledged,
}: {
  feature: FeatureDef
  machine: FeatureMachine
  acknowledged: boolean | undefined
}) {
  const { run, busy, error } = useAction()
  const f = machine.features[feature.id]
  if (f === undefined) return null
  const save = (value: boolean | null) => {
    const patch = featurePatch(feature, machine, value)
    if (patch === null || patch === 'confirm') return
    run(() => saveNodePolicyFn({ data: patch }))
  }
  return (
    <li className="flex flex-wrap items-center gap-x-3 gap-y-1 py-1 text-[0.8rem]">
      <span className="min-w-44 text-foreground">{feature.label}</span>
      <Chip tone={f.effective && !f.refused ? 'ok' : 'muted'}>{f.effective ? 'on' : 'off'}</Chip>
      {f.override === null ? (
        <span className={CELL_QUIET}>fleet default ({feature.default ? 'on' : 'off'})</span>
      ) : (
        <Chip tone="info">set for this machine</Chip>
      )}
      {f.refused && <Chip tone="warn">refused by the machine</Chip>}
      {acknowledged === false && <Chip tone="muted">not yet reported back</Chip>}
      <span className="ml-auto flex gap-1">
        {feature.key === 'santree' && !f.effective ? (
          <Link
            className="text-[0.8rem] underline"
            to="/settings"
            search={santreeConfirm(machine.id)}
          >
            Turn on…
          </Link>
        ) : (
          <Button size="sm" variant="outline" disabled={busy} onClick={() => save(!f.effective)}>
            {f.effective ? 'Turn off' : 'Turn on'}
          </Button>
        )}
        {f.override !== null && (
          <Button size="sm" variant="ghost" disabled={busy} onClick={() => save(null)}>
            Reset
          </Button>
        )}
      </span>
      {error !== null && <span className="w-full text-danger">{error}</span>}
    </li>
  )
}

/** What the machine last said it was asked, for a key, if it said. */
function reported(
  machines: MachinesData | null,
  id: string,
  key: string | null,
): boolean | undefined {
  const p = machines?.machines.find((x) => x.node?.id === id)?.status?.policy
  if (p === undefined) return undefined
  // The machine's status names what the box asked, in its own words
  // (agent core/status.rs `Policy`).
  switch (key) {
    case 'claudeRemoteControl':
      return p.claude_remote_control
    case 'santree':
      return p.santree ?? false
    case 'runners':
      return p.runners?.enabled ?? false
    case 'gameReaders':
      return p.game_readers
    default:
      return key?.startsWith('integrations.')
        ? (p.integrations ?? []).includes(key.slice('integrations.'.length))
        : undefined
  }
}

function MachineRow({
  machine,
  features,
  machines,
}: {
  machine: FeatureMachine
  features: FeatureDef[]
  machines: MachinesData | null
}) {
  const row = machines?.machines.find((x) => x.node?.id === machine.id)?.node ?? null
  return (
    <li className={ROW}>
      <div className="flex flex-wrap items-center gap-x-3">
        <span className="text-foreground">{machine.name}</span>
        <Mono className="text-muted-foreground">{machine.os}</Mono>
        <Chip tone={machine.connected ? 'ok' : 'muted'}>
          {machine.connected ? 'connected' : 'away'}
        </Chip>
        {!machine.connected && machine.lastSeen !== null && (
          <span className={CELL_QUIET}>
            last seen <Ago at={machine.lastSeen} />
          </span>
        )}
        {row?.policyChangedBy != null && (
          <span className={`ml-auto ${CELL_QUIET}`}>
            policy last changed by {row.policyChangedBy}
          </span>
        )}
      </div>
      <ul className="m-0 list-none p-0">
        {features.map((f) => {
          const told = reported(machines, machine.id, f.key)
          const state = machine.features[f.id]
          return (
            <FeatureCell
              key={f.id}
              feature={f}
              machine={machine}
              acknowledged={
                told === undefined || state === undefined ? undefined : told === state.effective
              }
            />
          )
        })}
      </ul>
    </li>
  )
}

export function Features({
  placement,
  switches,
  machines,
}: {
  placement: Placement
  switches: ModuleSwitch[]
  machines: MachinesData | null
}) {
  const perMachine = placement.features.filter((f) => f.scope === 'machine')
  const boxWide = placement.features.filter((f) => f.scope === 'box')
  const names = new Map(placement.machines.map((m) => [m.id, m.name]))
  const sync = placement.gateway.lastSync
  return (
    <div className={SECTIONS}>
      <Section
        title="Per machine"
        description="What each machine may offer: the fleet's default, unless set for that machine."
        aside={<>{String(placement.machines.length)} machines</>}
        body={
          placement.machines.length === 0 ? (
            <p className={`${NOTE_SHOWN} px-5 py-4`}>No approved machine yet.</p>
          ) : (
            <ul className="m-0 list-none p-0">
              {placement.machines.map((m) => (
                <MachineRow key={m.id} machine={m} features={perMachine} machines={machines} />
              ))}
            </ul>
          )
        }
      >
        <p className={NOTE}>
          A machine's own settings can refuse a feature; that wins, whatever the box asks. Turning a
          feature on lets the machine offer it; it never moves a service there. Santree turns on
          through its confirmation on the Machines tab.
        </p>
      </Section>
      <Section
        title="This box"
        description="Features the box runs for every machine."
        body={
          <ul className="m-0 list-none p-0">
            {boxWide.map((f) => {
              const sw = switches.find((s) => s.id === f.module)
              const running = sw?.running ?? f.enabled === true
              const desired = sw?.desired ?? running
              return (
                <li key={f.id} className={ROW}>
                  <div className="flex flex-wrap items-center gap-x-3">
                    <span className="text-foreground">{f.label}</span>
                    <Mono className="text-muted-foreground">{f.module}</Mono>
                    <Chip tone={running ? 'ok' : 'muted'}>{running ? 'on' : 'off'}</Chip>
                    {desired !== running && (
                      <Chip tone="warn">{desired ? 'on after Apply' : 'off after Apply'}</Chip>
                    )}
                  </div>
                </li>
              )
            })}
          </ul>
        }
      />
      <Histories kept={placement.kept} />
      <Section
        title="Model aliases"
        description="Which machine serves each model name through the box's gateway."
        aside={<>{String(placement.aliases.length)} aliases</>}
        body={
          placement.aliases.length === 0 ? (
            <p className={`${NOTE_SHOWN} px-5 py-4`}>No machine offers a model yet.</p>
          ) : (
            <ul className="m-0 list-none p-0">
              {placement.aliases.map((a) => (
                <AliasRow
                  key={a.alias}
                  view={a}
                  placement={placement}
                  switches={switches}
                  names={names}
                />
              ))}
            </ul>
          )
        }
      >
        {placement.gateway.error !== null && (
          <p className={`${NOTE_SHOWN} text-danger`}>
            The gateway's routes could not be read: {placement.gateway.error}
          </p>
        )}
        {sync !== null && sync.error !== null && (
          <p className={`${NOTE_SHOWN} text-danger`}>The last sync stopped: {sync.error}</p>
        )}
        <p className={NOTE}>
          Only you move a name: a second machine offering the same model is listed, not served. When
          the serving machine sleeps the name is kept on it and shown unavailable; nothing moves
          elsewhere. Assigning checks the chosen machine's model and its own settings first.
        </p>
      </Section>
    </div>
  )
}
