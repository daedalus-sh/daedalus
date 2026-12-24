import { type ReactNode, useEffect, useState } from 'react'
import type { SettingKey } from '../../host/controller/generated'
import { slugOf } from '../../lib/nodes-file'
import type { NodeRow } from '../../lib/repo/nodes'
import { MAX_PARALLEL } from '../../lib/runners'
import { fetchMachinesFn } from '../../server/nodes'
import { Ago } from '../ago'
import type { Here } from '../this-computer/use-computer'
import { plain } from '../this-computer/words'
import { Picker } from '../ui/picker'
import { Switch } from '../ui/switch'
import { Field, Group, PLACE, Setting } from './kit'
import { type PolicyEditor, usePolicyEditor } from './policy'
import { SantreeGrant } from './santree-grant'
import { EndAccess, Forget, Leave, Link, OnlyHere, WhenWrong } from './settings-here'
import { Models } from './settings-models'
import { Updates } from './settings-updates'
import type { View } from './view'

// What a computer may do and what it is called. The server keeps most of it; the three switches a
// computer also has itself are changed there directly when it is the one the app runs on.

export function Settings({ v, askSantree }: { v: View; askSantree: boolean }) {
  return v.known ? <Kept v={v} askSantree={askSantree} /> : <All v={v} ed={null} />
}

function Kept({ v, askSantree }: { v: View; askSantree: boolean }) {
  return <All v={v} ed={usePolicyEditor(v.d.node, { askSantree })} />
}

function All({ v, ed }: { v: View; ed: PolicyEditor | null }) {
  const { here, d } = v
  const n = d.node
  // Turned away, nothing here reaches it: what is left is to forget it.
  if (here === null && n.state !== 'approved')
    return (
      <div className="max-w-[46rem]">
        <Forget n={n} />
        <Link v={v} />
      </div>
    )
  return (
    <div className="max-w-[46rem]">
      {ed === null && (
        <p className="m-0 mb-8 text-body text-muted-foreground">
          Its name and what the server keeps of it show when the server answers.
        </p>
      )}
      {ed !== null && <Names ed={ed} n={n} />}
      <Group title="What it does" place={PLACE('What it does')}>
        {here === null ? ed !== null && <FromAfar ed={ed} /> : <Local here={here} />}
        <Apps v={v} />
        {ed !== null && (
          <>
            <Setting
              name="Tell me when it is gone"
              what="A mail when it has been away for 5 minutes. Off for a laptop that sleeps."
              wrong={ed.wrong('alertLinkDown')}
            >
              <Switch
                checked={ed.alertLink}
                disabled={ed.busy}
                onCheckedChange={ed.setAlertLink}
                aria-label="Tell me when it is gone"
              />
            </Setting>
            <Setting
              name="Claude works in"
              what="A project Claude was used in before and trusts. Empty takes the one used last."
              wrong={ed.wrong('claudeWorkdir')}
              wide
            >
              <Field
                label="Claude works in"
                value={ed.workdir}
                saved={n.policy.claudeWorkdir ?? ''}
                placeholder="The last project used"
                maxLength={260}
                disabled={ed.busy}
                onChange={ed.setWorkdir}
                onDone={ed.saveWorkdir}
              />
            </Setting>
            {n.os === 'macos' && <Runners ed={ed} n={n} />}
            {here === null && <Santree ed={ed} v={v} />}
          </>
        )}
      </Group>
      {ed !== null && <Models ed={ed} n={n} />}
      <Updates v={v} ed={ed} />
      {here !== null && <OnlyHere here={here} />}
      <Link v={v} />
      {here !== null && <WhenWrong here={here} />}
      {here !== null ? <Leave here={here} /> : <EndAccess n={n} />}
    </div>
  )
}

/** `HH:MM`, local, of an ISO stamp; the day too when it is not today. */
function changedBy(n: NodeRow): ReactNode {
  const who =
    n.policyChangedBy === `node:${n.id}` ? 'on the computer itself' : `by ${n.policyChangedBy}`
  return (
    <>
      Last changed {who}
      {n.policyChangedAt !== null && (
        <>
          , <Ago at={n.policyChangedAt} />
        </>
      )}
    </>
  )
}

function Names({ ed, n }: { ed: PolicyEditor; n: NodeRow }) {
  // The network's own name is not part of what a page knows from the start.
  const [domain, setDomain] = useState<string | null>(null)
  useEffect(() => {
    let live = true
    fetchMachinesFn().then(
      (m) => live && setDomain(m.lanDomain),
      () => undefined,
    )
    return () => {
      live = false
    }
  }, [])
  const label = ed.netName || slugOf(n.hostname)
  return (
    <Group
      title="Name"
      place={PLACE('Name')}
      note={n.policyChangedBy === null ? 'Each change is saved at once.' : changedBy(n)}
    >
      <Setting
        name="Called"
        what={`Empty means ${n.hostname}.`}
        wrong={ed.wrong('displayName')}
        wide
      >
        <Field
          label="Called"
          value={ed.name}
          saved={n.policy.displayName ?? ''}
          placeholder={n.hostname}
          maxLength={40}
          disabled={ed.busy}
          onChange={ed.setName}
          onDone={ed.saveName}
        />
      </Setting>
      <Setting
        name="On the network"
        what={
          n.namedByHousehold
            ? 'Its address is reserved by hand in Settings › General, and that name wins.'
            : `Found as ${label}${domain === null ? '' : `.${domain}`} after the next apply.`
        }
        wrong={
          ed.netNameBad
            ? 'Letters, digits and hyphens, 32 at most, no hyphen at an end.'
            : ed.wrong('name')
        }
        wide
      >
        <Field
          label="Name on the network"
          value={ed.netName}
          saved={n.policy.name ?? ''}
          placeholder={slugOf(n.hostname)}
          maxLength={32}
          disabled={ed.busy}
          invalid={ed.netNameBad}
          onChange={ed.setNetName}
          onDone={ed.saveNetName}
        />
      </Setting>
    </Group>
  )
}

const AWAKE = {
  name: 'Stay awake',
  what: 'It does not go to sleep by itself while Daedalus runs.',
}
const CLAUDE = {
  name: 'Claude from anywhere',
  what: 'Claude runs here, and you drive it from claude.ai or your phone.',
}
const SANTREE = {
  name: 'Santree',
  what: 'Santree here opens terminals and runs commands on the server.',
}

/** Asked of the server, which tells the computer. */
function FromAfar({ ed }: { ed: PolicyEditor }) {
  return (
    <>
      <Setting {...AWAKE} wrong={ed.wrong('awakeHold')}>
        <Switch
          checked={ed.awake}
          disabled={ed.busy}
          onCheckedChange={ed.setAwake}
          aria-label={AWAKE.name}
        />
      </Setting>
      <Setting {...CLAUDE} wrong={ed.wrong('claudeRemoteControl')}>
        <Switch
          checked={ed.claude}
          disabled={ed.busy}
          onCheckedChange={ed.setClaude}
          aria-label={CLAUDE.name}
        />
      </Setting>
    </>
  )
}

/** Asked of the computer itself. */
function Local({ here }: { here: Here }) {
  const { c } = here
  const s = c.dashboard?.status
  if (s === undefined) return null
  const { settings } = s
  const rows: { key: SettingKey; name: string; what: string }[] = [
    { key: 'awake_hold', ...AWAKE },
    { key: 'claude_remote_control', ...CLAUDE },
    ...(s.santree === null ? [] : [{ key: 'santree' as const, ...SANTREE }]),
  ]
  return (
    <>
      {rows.map((r) => {
        const waits = settings.pending.find((p) => p.key === r.key)
        const failed = settings.failed.find((f) => f.key === r.key)
        const wrong =
          failed !== undefined
            ? `Not changed: ${failed.why}`
            : r.key === 'awake_hold'
              ? s.hold_error
              : null
        return (
          <Setting
            key={r.key}
            name={r.name}
            what={
              waits === undefined
                ? r.what
                : waits.via === 'box'
                  ? 'Waiting for the server to agree.'
                  : 'Being changed.'
            }
            {...(wrong === null ? {} : { wrong })}
          >
            <Switch
              aria-label={r.name}
              checked={waits?.want ?? settings[r.key]}
              disabled={!c.mayChange || here.busy || waits !== undefined}
              onCheckedChange={(value) => here.ask({ do: 'set', key: r.key, value })}
            />
          </Setting>
        )
      })}
      {!c.mayChange && (
        <p className="m-0 border-border border-t py-3 text-ui text-muted-foreground">
          {settings.operator === null
            ? 'These cannot be changed from your account on this computer.'
            : `Only ${settings.operator} can change these on this computer.`}
        </p>
      )}
    </>
  )
}

/** Apps in containers here: said at the computer, never by the server. */
function Apps({ v: { d, here } }: { v: View }) {
  const r = d.status?.containers
  if (r == null) return null
  // An app whose folder's disk is away says so itself.
  const waits = r.apps.flatMap((a) => (a.waiting === null ? [] : [`${a.name}: ${a.waiting}`]))
  const wrong = r.problem ?? (waits.length === 0 ? null : waits.join(' '))
  return (
    <Setting
      name="Run apps"
      what={
        r.doing !== null
          ? `${r.doing}.`
          : here === null
            ? 'Changed on the computer itself.'
            : 'Apps from your server run here, in containers. Off removes them and keeps their folders.'
      }
      {...(wrong === null ? {} : { wrong })}
    >
      {here === null ? (
        <span className="text-body text-muted-foreground">{r.on ? 'On' : 'Off'}</span>
      ) : (
        <Switch
          aria-label="Run apps"
          checked={r.on}
          disabled={here.busy || !here.c.mayChange}
          onCheckedChange={(on) => here.ask({ do: 'run_apps', on })}
        />
      )}
    </Setting>
  )
}

function Runners({ ed, n }: { ed: PolicyEditor; n: NodeRow }) {
  const release = n.policy.runnersPin?.version ?? null
  return (
    <Setting
      name="Jobs from GitHub"
      what={`Builds of your own repositories that ask for a Mac run here, as whoever is logged in. A stranger’s pull request never does.${ed.runners && release !== null ? ` GitHub’s runner ${release.replace(/^v/, '')}.` : ''}`}
      wrong={ed.wrong('runners') ?? ed.wrong('runnersParallel')}
      wide
    >
      {ed.runners && (
        <Picker
          value={String(ed.runnersParallel)}
          disabled={ed.busy}
          onChange={(x) => ed.setRunnersParallel(Number(x))}
          options={Array.from({ length: MAX_PARALLEL }, (_, i) => ({
            value: String(i + 1),
            label: `${String(i + 1)} at a time`,
          }))}
          aria-label="Jobs at a time"
          className="w-36"
        />
      )}
      <Switch
        className="ml-auto"
        checked={ed.runners}
        disabled={ed.busy}
        onCheckedChange={ed.setRunners}
        aria-label="Jobs from GitHub"
      />
    </Setting>
  )
}

function Santree({ ed, v: { d } }: { ed: PolicyEditor; v: View }) {
  const s = d.status
  return (
    <Setting
      name={SANTREE.name}
      what={SANTREE.what}
      wrong={ed.wrong('santree')}
      below={
        ed.askingSantree &&
        !ed.santree && (
          <SantreeGrant
            n={d.node}
            os={s?.os_name || plain(d.node.os)}
            agentVersion={s?.version ?? d.node.agentVersion}
            onClose={ed.closeSantree}
          />
        )
      }
    >
      <Switch
        checked={ed.santree || ed.askingSantree}
        disabled={ed.busy}
        onCheckedChange={(on) => (on || !ed.askingSantree ? ed.setSantree(on) : ed.closeSantree())}
        aria-label={SANTREE.name}
      />
    </Setting>
  )
}
