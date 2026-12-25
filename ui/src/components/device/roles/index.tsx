import { Link } from '@tanstack/react-router'
import { Undo2 } from 'lucide-react'
import type { ReactNode } from 'react'
import { cn } from '../../../lib/cn'
import type { MachinesData } from '../../../lib/dashboard/machines'
import type { ModuleSwitch } from '../../../lib/module-switch'
import { featurePatch } from '../../../lib/modules/features'
import type { FeatureDef, FeatureMachine, Placement } from '../../../lib/operation-types'
import { HERE } from '../../../lib/places'
import { useShown } from '../../../lib/shown'
import { saveNodePolicyFn } from '../../../server/nodes'
import { Jobs } from '../../server/jobs'
import { deviceTo } from '../../shell/open'
import { Button } from '../../ui/button'
import { Switch } from '../../ui/switch'
import { useAction } from '../../use-action'
import { Group, Nothing, Setting, Wrong } from '../kit'
import { BoxProvider, GatewaySync } from '../models'
import { State } from '../overview'
import { DevicePhoto } from '../photo'
import { AliasRow } from './alias'
import { Histories } from './kept'

// What each device does for the others: a switch per computer, the server's own part, and which of
// them answers for each model. A computer's own settings can refuse; that wins over the switch here.
// A model's name moves only when somebody assigns it: a second computer with the same model is
// listed, never used by itself.

const WHAT: Record<string, { name: string; what: string }> = {
  'model-hosting': { name: 'Models', what: 'Its models answer for the whole house' },
  'claude-code': { name: 'Claude', what: 'Start and open sessions there, from anywhere' },
  runners: { name: 'GitHub jobs', what: 'Builds of your repositories that need this computer' },
  santree: { name: 'Santree', what: 'Its terminals, opened on the home computer' },
  'deploy-platform': { name: 'Your apps', what: 'Builds them and keeps them running' },
  workspaces: { name: 'Projects', what: 'A copy of every repository, kept current' },
}
const nameOf = (f: FeatureDef) => WHAT[f.id]?.name ?? f.label
const whatOf = (f: FeatureDef) => WHAT[f.id]?.what ?? 'Reads your games while you play'

/** What the computer last said it was asked, for a key, if it said (agent core/status.rs `Policy`). */
function reported(
  machines: MachinesData | null,
  id: string,
  key: string | null,
): boolean | undefined {
  const p = machines?.machines.find((x) => x.node?.id === id)?.status?.policy
  if (p === undefined) return undefined
  switch (key) {
    case 'claudeRemoteControl':
      return p.claude_remote_control
    case 'santree':
      return p.santree ?? false
    case 'runners':
      return p.runners?.enabled ?? false
    default:
      return key?.startsWith('integrations.')
        ? (p.integrations ?? []).includes(key.slice('integrations.'.length))
        : undefined
  }
}

const NOTE = '@min-[44rem]/page:absolute @min-[44rem]/page:top-full @min-[44rem]/page:mt-0.5'

/** One computer's switch for one feature, and why it is not simply on or off. */
function Cell({
  feature,
  machine,
  told,
}: {
  feature: FeatureDef
  machine: FeatureMachine
  told: boolean | undefined
}) {
  const { run, busy, error } = useAction()
  const f = machine.features[feature.id]
  const [on, show] = useShown(f?.effective ?? false, busy, error !== null)
  const save = (value: boolean | null) => {
    const patch = featurePatch(feature, machine, value)
    if (patch === null || patch === 'confirm') return
    run(() => saveNodePolicyFn({ data: patch }))
  }
  const wait = f !== undefined && machine.connected && told !== undefined && told !== f.effective
  const note =
    error ??
    (f === undefined
      ? null
      : f.refused
        ? 'Refused there'
        : wait
          ? 'Not taken yet'
          : f.override !== null && f.override !== feature.default
            ? 'reset'
            : null)
  return (
    <li
      className={cn(
        // What it says stands under the switch without moving it off the row's line.
        'relative flex min-w-0 flex-col items-center justify-center text-center text-note text-muted-foreground',
        '@max-[44rem]/page:min-h-11',
        '@max-[44rem]/page:flex-row @max-[44rem]/page:flex-wrap @max-[44rem]/page:text-right',
        '@max-[44rem]/page:justify-end',
        '@max-[44rem]/page:gap-3',
      )}
    >
      <span className={cn('mr-auto hidden text-ui', '@max-[44rem]/page:inline')}>
        {machine.name}
      </span>
      {note === 'reset' ? (
        <Button
          size="icon-sm"
          variant="ghost"
          disabled={busy}
          className="@min-[44rem]/page:absolute @min-[44rem]/page:left-[calc(50%+22px)]"
          title={`Set back: every computer starts with this ${feature.default === true ? 'on' : 'off'}`}
          aria-label={`Set ${nameOf(feature)} on ${machine.name} back`}
          onClick={() => save(null)}
        >
          <Undo2 />
        </Button>
      ) : (
        note !== null && (
          <span
            className={cn(
              // A sentence takes its room; a word stands under the switch.
              error === null ? NOTE : 'order-last basis-full text-danger-ink',
              f?.refused === true && error === null && 'text-warning-ink',
            )}
          >
            {note}
          </span>
        )
      )}
      {f === undefined ? (
        <span className="text-ui">Not there</span>
      ) : feature.key === 'santree' && !f.effective ? (
        // Its page asks once more: it is a shell on the server.
        <Button asChild size="sm" variant="outline">
          <Link
            to="/computers/$id"
            params={{ id: machine.id }}
            search={{ tab: 'settings', santree: 'on' }}
            aria-label={`Turn on ${nameOf(feature)} on ${machine.name}`}
          >
            Turn on…
          </Link>
        </Button>
      ) : (
        <Switch
          checked={on}
          disabled={busy}
          aria-label={`${nameOf(feature)} on ${machine.name}`}
          onCheckedChange={(v) => {
            show(v)
            save(v)
          }}
        />
      )}
    </li>
  )
}

/** Columns: the feature, then one a computer. */
const cols = (n: number) => ({ '--cols': `minmax(0,1fr) repeat(${String(n)}, 8.5rem)` }) as object
const GRID =
  'grid items-center gap-x-3 grid-cols-(--cols) @max-[44rem]/page:grid-cols-1 @max-[44rem]/page:gap-y-1'

function Computers({
  placement,
  machines,
}: {
  placement: Placement
  machines: MachinesData | null
}) {
  const all = placement.machines
  const features = placement.features.filter((f) => f.scope === 'machine')
  if (all.length === 0) return <Nothing>No computer has joined yet.</Nothing>
  return (
    <div style={cols(all.length)}>
      <div className={cn(GRID, 'items-start pb-3', '@max-[44rem]/page:hidden')}>
        <span />
        {all.map((m) => {
          const shape = machines?.machines.find((x) => x.node?.id === m.id)
          return (
            <Link
              key={m.id}
              {...deviceTo(m.id)}
              className="flex min-w-0 flex-col items-center gap-2 text-center text-ui font-semibold text-balance text-foreground"
            >
              <DevicePhoto
                os={m.os}
                name={m.name}
                model={shape?.shape?.model ?? shape?.node?.device?.model ?? null}
                hardware={shape?.node?.policy.hardware}
                asleep={!m.connected}
                className="h-16 w-28"
              />
              <span className="line-clamp-2 w-full">{m.name}</span>
            </Link>
          )
        })}
      </div>
      <ul className="m-0 list-none p-0">
        {features.map((f) => (
          <li key={f.id} className={cn(GRID, 'border-border border-t py-3.5')}>
            <span className="min-w-0">
              <span className="block text-body font-semibold">{nameOf(f)}</span>
              <span className="block text-ui text-muted-foreground">{whatOf(f)}</span>
            </span>
            <ul className="contents">
              {all.map((m) => (
                <Cell key={m.id} feature={f} machine={m} told={reported(machines, m.id, f.key)} />
              ))}
            </ul>
          </li>
        ))}
      </ul>
    </div>
  )
}

function ServersPart({ f, switches }: { f: FeatureDef; switches: ModuleSwitch[] }) {
  const sw = switches.find((s) => s.id === f.module)
  const running = sw?.running ?? f.enabled === true
  const desired = sw?.desired ?? running
  let state: ReactNode = running ? <State dot="ok">On</State> : <State dot="off">Off</State>
  if (desired !== running)
    state = <State dot="warn">{desired ? 'On after Apply' : 'Off after Apply'}</State>
  return (
    <Setting name={nameOf(f)} what={whatOf(f)}>
      <span className="text-body text-muted-foreground">{state}</span>
    </Setting>
  )
}

export function Roles({
  placement,
  switches,
  machines,
}: {
  placement: Placement | null
  switches: ModuleSwitch[]
  machines: MachinesData | null
}) {
  if (placement === null)
    return <Nothing>Your home does not say yet what each computer does. Update it first.</Nothing>
  const names = new Map(placement.machines.map((m) => [m.id, m.name]))
  const sync = placement.gateway.lastSync
  return (
    <>
      <Group title="Computers" place="computers/roles#Computers">
        <Computers placement={placement} machines={machines} />
      </Group>
      <Group
        title="Who answers for the models"
        place="computers/roles#Models"
        note="A name is answered by the computers you give it to, and by no other. When none of them is awake, whoever asks is told so."
      >
        {placement.gateway.error !== null && (
          <Wrong>What is served now could not be read: {placement.gateway.error}</Wrong>
        )}
        {sync !== null && sync.error !== null && (
          <Wrong>The last change did not go through: {sync.error}</Wrong>
        )}
        {placement.aliases.length === 0 ? (
          <Nothing>No computer offers a model yet.</Nothing>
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
        )}
      </Group>
      <Group title={HERE.label} place="computers/roles#Home computer">
        {machines?.here != null && <Jobs holds={machines.here.holds} />}
        {placement.features
          .filter((f) => f.scope === 'box')
          .map((f) => (
            <ServersPart key={f.id} f={f} switches={switches} />
          ))}
        <BoxProvider />
        <GatewaySync />
      </Group>
      <Histories kept={placement.kept} />
    </>
  )
}
