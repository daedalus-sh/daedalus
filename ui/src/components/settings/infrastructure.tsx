import { Link } from '@tanstack/react-router'
import { Blocks } from 'lucide-react'
import { useState } from 'react'
import { called } from '../../lib/called'
import { num } from '../../lib/format'
import { type ModuleSwitch, structuralWhy } from '../../lib/module-switch'
import { providerOf, type SwitchPreview, switchPreview } from '../../lib/modules/infrastructure'
import type { Catalog, Need, Roles } from '../../lib/operation-types'
import { setModuleEnabledFn } from '../../server/modules'
import { AllLink, Face, Row, Rows } from '../home/rows'
import { PageState, SidePanel } from '../parts'
import { useAddress } from '../server/addresses'
import { ServiceSettingsButton } from '../service-settings'
import { EMPTY } from '../tokens'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { startHere, useArmedKey, useOpener } from '../use-armed'
import { Dot, Facts, Section } from '../viz'
import { CannotStop, nameOf, Others, otherModules } from './other-modules'

// Server › System › Who does what: each job of the server and the one program that does it. A job
// something cannot do without has no switch. Any other says first what stops with it and what would
// miss it; then the switch waits for Apply.

const JOBS: Record<string, [job: string, does: string]> = {
  'ai-gateway': ['AI requests', 'Sends each one to its model'],
  database: ['Database', 'Keeps what your apps know'],
  deployment: ['Your own apps', 'Runs them, and puts new versions live'],
  dns: ['Names', 'Answers every name asked at home'],
  heartbeats: ['Timed jobs', 'Notices when one did not run'],
  ingress: ['The web door', 'Leads each address to its app'],
  'log-store': ['Reading logs', 'Finds the lines again'],
  logs: ['Logs', 'Keeps every line that was written'],
  monitoring: ['Measuring', 'Keeps every figure'],
  'object-storage': ['Files of apps', 'Keeps what they are given'],
  'package-mirror': ['Packages', 'A copy of npm at home'],
  probes: ['Health', 'Asks every address if it answers'],
  publication: ['From the internet', 'Lets others in, to what you opened'],
  registry: ['Images', 'Keeps every app that was built'],
  'remote-access': ['Your VPN', 'Lets you in from anywhere'],
  'sign-in': ['Signing in', 'Knows who may come in'],
  'web-search': ['Web search', 'Looks things up for your models'],
  'vpn-egress': ['Rented exits', 'What leaves under another address'],
}
const jobOf = (role: string): [string, string] => JOBS[role] ?? [role.replace(/-/g, ' '), '']

export function Infrastructure({
  roles,
  switches,
  catalog,
}: {
  roles: Roles
  switches: ModuleSwitch[]
  /** What Add apps switches; null while the controller does not say. */
  catalog: Catalog | null
}) {
  const [open, setOpen] = useState<string | null>(null)
  const who = useAddress()
  const jobs = Object.keys(roles.roles).sort((a, b) => jobOf(a)[0].localeCompare(jobOf(b)[0]))
  const covered = new Set([...Object.keys(roles.modules), ...Object.keys(catalog?.entries ?? {})])
  const others = otherModules(switches, covered)
  const off = switches.filter((m) => !m.running && !others.includes(m))
  const undone = jobs.filter((j) => {
    const role = roles.roles[j]
    return role !== undefined && providerOf(role, roles.modules)?.provider.enabled !== true
  }).length
  const step = (by: 1 | -1) => setOpen((was) => jobs[jobs.indexOf(was ?? '') + by] ?? was)
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={undone > 0 ? 'off' : 'ok'} />
          {undone > 0
            ? `${num(undone)} of ${num(jobs.length)} jobs have nobody`
            : `${num(jobs.length)} jobs, all done`}
        </span>
      </PageState>
      <div className="flex flex-col gap-11">
        <Section title="One job, one program">
          <Rows label="Jobs of the server">
            {jobs.map((j) => (
              <Job
                key={j}
                job={j}
                roles={roles}
                switches={switches}
                onOpen={() => setOpen(open === j ? null : j)}
              />
            ))}
          </Rows>
        </Section>
        <Others rows={others.filter((m) => !m.structural)} />
        <CannotStop rows={switches.filter((m) => m.structural && !(m.id in roles.modules))} />
        {off.length > 0 && (
          <Section title="Turned off" aside={<AllLink to={{ to: '/catalog' }}>Add apps</AllLink>}>
            <Rows label="Turned off">
              {off.map((m) => {
                const w = who(m.id)
                return (
                  <Row
                    key={m.id}
                    to={{ to: '/catalog' }}
                    face={
                      <Face
                        owner={w.owner ?? { kind: 'module', id: m.id, name: m.id }}
                        icon={Blocks}
                      />
                    }
                    name={nameOf(m.id, w.owner)}
                    what="Nothing of it runs. What it kept is still here"
                    value={m.desired ? 'On after Apply' : null}
                  />
                )
              })}
            </Rows>
          </Section>
        )}
      </div>
      {open !== null && (
        <JobPanel
          key={open}
          job={open}
          roles={roles}
          switches={switches}
          onClose={() => setOpen(null)}
          onStep={step}
        />
      )}
    </>
  )
}

type Of = { job: string; roles: Roles; switches: ModuleSwitch[] }

function useJob({ job, roles, switches }: Of) {
  const role = roles.roles[job]
  const found = role === undefined ? null : providerOf(role, roles.modules)
  const sw = switches.find((s) => s.id === found?.id)
  const running = sw?.running ?? found?.provider.enabled ?? false
  const desired = sw?.desired ?? running
  const needs = (
    role !== undefined && role.consumers.length > 0
      ? role.consumers
      : (found?.provider.dependents ?? [])
  ).filter((d) => d.enabled)
  const may = found !== null && sw !== undefined && !sw.structural && role?.required !== true
  return { found, sw, running, desired, needs, may, required: role?.required === true }
}

/** Many programs of one module: the picture is of the one that does this job. */
const markFor = (job: string, id: string): string => (job === 'vpn-egress' ? 'gluetun' : id)

function Job({ onOpen, ...of }: Of & { onOpen: () => void }) {
  const { found, running, desired, needs } = useJob(of)
  const [name, does] = jobOf(of.job)
  return (
    <Row
      onClick={onOpen}
      face={
        <Face
          owner={
            found === null
              ? null
              : { kind: 'module', id: markFor(of.job, found.id), name: found.provider.name }
          }
          icon={Blocks}
        />
      }
      name={name}
      what={found === null ? 'Nobody does it' : `${found.provider.name}. ${does}`}
      value={
        desired !== running
          ? desired
            ? 'On after Apply'
            : 'Off after Apply'
          : !running
            ? 'Off'
            : needs.length > 0
              ? `${num(needs.length)} ${needs.length === 1 ? 'needs' : 'need'} it`
              : null
      }
    />
  )
}

/** Long enough to read what stops with it. */
const QUESTION_MS = 60_000

function JobPanel({
  onClose,
  onStep,
  ...of
}: Of & { onClose: () => void; onStep: (by: 1 | -1) => void }) {
  const j = useJob(of)
  const [asked, ask, leave] = useArmedKey<boolean>(QUESTION_MS)
  const opener = useOpener(asked !== null, true)
  const { run, busy, error, clear } = useAction()
  const [name, does] = jobOf(of.job)
  const { found } = j
  const p = found === null || asked === null ? null : switchPreview(found.provider, asked)
  return (
    <SidePanel
      title={name}
      face={
        <Face
          size={40}
          owner={
            found === null
              ? null
              : { kind: 'module', id: markFor(of.job, found.id), name: found.provider.name }
          }
          icon={Blocks}
        />
      }
      state={
        found === null
          ? 'Nobody does it'
          : `${found.provider.name}, ${j.running ? 'on' : 'off'}${j.desired === j.running ? '' : j.desired ? ', on after Apply' : ', off after Apply'}`
      }
      onClose={onClose}
      onStep={onStep}
      actions={
        found === null ? undefined : p !== null ? (
          <>
            <Button
              disabled={p.refused || busy}
              onClick={() =>
                run(async () => {
                  const r = await setModuleEnabledFn({
                    data: { id: found.id, enabled: asked === true },
                  })
                  if (r.ok) leave()
                  return r
                })
              }
            >
              {asked === true
                ? busy
                  ? 'Turning on'
                  : 'Turn on'
                : busy
                  ? 'Turning off'
                  : 'Turn off'}
            </Button>
            <Button
              ref={startHere}
              variant="outline"
              disabled={busy}
              onClick={() => {
                clear()
                leave()
              }}
            >
              Cancel
            </Button>
          </>
        ) : (
          <>
            {j.may && (
              <Button ref={opener} variant="outline" onClick={() => ask(!j.desired)}>
                {j.desired ? 'Turn off' : 'Turn on'}
              </Button>
            )}
            <ServiceSettingsButton ids={[found.id]} label="Its settings" />
          </>
        )
      }
    >
      {p !== null ? (
        <Before p={p} on={asked === true} />
      ) : (
        <>
          {does !== '' && <p className="m-0 text-muted-foreground">{does}.</p>}
          <Section title="What needs it" aside={num(j.needs.length)}>
            <Needs list={j.needs} />
          </Section>
          {found !== null && (
            <Section title="What it runs">
              <Facts
                list
                rows={[
                  {
                    k: 'Containers',
                    v: found.provider.impact.runs.map(called).join(', ') || 'None',
                  },
                  { k: 'Helpers', v: num(found.provider.impact.units.length) },
                ]}
              />
            </Section>
          )}
          {!j.may && found !== null && (
            <p className="m-0 text-muted-foreground text-ui">
              {j.sw?.structural === true
                ? `It cannot be turned off: ${structuralWhy(j.sw)}.`
                : 'It cannot be turned off while something needs it.'}
            </p>
          )}
        </>
      )}
      {error !== null && (
        <p role="alert" className="m-0 text-danger-ink text-ui">
          {error}
        </p>
      )}
    </SidePanel>
  )
}

function Needs({ list }: { list: Need[] }) {
  const who = useAddress()
  if (list.length === 0) return <p className={EMPTY}>Nothing now.</p>
  return (
    <ul className="m-0 list-none p-0">
      {list.map((d) => {
        const w = who(d.module)
        return (
          <li
            key={`${d.module}/${d.need}`}
            className="flex items-start gap-3 border-border border-b py-2.5 text-ui last:border-b-0"
          >
            <Face size={24} owner={w.owner} icon={Blocks} />
            <span className="min-w-0">
              <span className="font-semibold">{nameOf(d.module, w.owner)}</span>
              <span className="text-muted-foreground">
                {d.missing === 'block' ? ' stops without it' : ' goes on without it'}
              </span>
              <span className="block text-muted-foreground text-note">{d.reason}</span>
            </span>
          </li>
        )
      })}
    </ul>
  )
}

/** What the switch takes, before it is asked for. */
function Before({ p, on }: { p: SwitchPreview; on: boolean }) {
  const names = (l: Need[]) => l.map((d) => d.module).join(', ')
  return (
    <>
      {p.blocking.length > 0 && (
        <p className="m-0 text-danger-ink">
          {`Not possible: ${names(p.blocking)} cannot go on without it. Turn those off first.`}
        </p>
      )}
      <Facts
        list
        rows={[
          { k: on ? 'Starts' : 'Stops', v: p.runs.map(called).join(', ') || 'No container' },
          { k: 'Helpers with it', v: p.units.length === 0 ? 'None' : num(p.units.length) },
          ...p.degrading.map((d) => ({ k: `${d.module} goes on`, v: d.reason })),
        ]}
      />
      {p.units.length > 0 && (
        <p className="m-0 font-mono text-muted-foreground text-note [overflow-wrap:anywhere]">
          {p.units.join(', ')}
        </p>
      )}
      <p className="m-0 text-muted-foreground text-ui">
        This is what it says of itself. What really stopped is told after Apply. What it keeps
        stays.{' '}
        {!on && (
          <>
            Turn it on again{' '}
            <Link to="/settings" search={{ tab: 'infrastructure' }}>
              here
            </Link>
            .
          </>
        )}
      </p>
    </>
  )
}
