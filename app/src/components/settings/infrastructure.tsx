import { Link } from '@tanstack/react-router'
import { useState } from 'react'
import { cn } from '../../lib/cn'
import type { ModuleSwitch } from '../../lib/module-switch'
import { providerOf, type SwitchPreview, switchPreview } from '../../lib/modules/infrastructure'
import type { Accounts as AccountsData, Need, Roles } from '../../server/infrastructure'
import { setModuleEnabledFn } from '../../server/modules'
import { CELL_QUIET } from '../table'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { Chip } from '../viz'
import { Mono, NOTE, SECTIONS, Section } from './shared'

// Settings › Infrastructure (wave 6.6.4): each role, its provider, its state
// and what depends on it. A role whose dependents block without it has no
// switch. An optional one does, and the switch first says what it takes: the
// provider's runs and units, the dependents that would refuse, the ones that
// would degrade. Only then can it be added to the draft, as the module switch
// that already exists, landed by Apply. What an Apply actually restarted is
// the Apply's own report; this is the prediction, and says so.

const ROW = 'flex flex-col gap-2 border-hairline border-b px-5 py-4 last:border-b-0'

function Dependents({ list }: { list: Need[] }) {
  const live = list.filter((d) => d.enabled)
  if (live.length === 0)
    return <span className={CELL_QUIET}>Nothing that is on depends on it.</span>
  return (
    <ul className="m-0 flex list-none flex-col gap-1 p-0 text-[0.8rem]">
      {live.map((d) => (
        <li key={`${d.module}/${d.need}`} className="flex flex-wrap items-baseline gap-x-2">
          <Mono className="text-foreground">{d.module}</Mono>
          <Chip tone={d.missing === 'block' ? 'warn' : 'info'}>
            {d.missing === 'block' ? 'needs it' : 'works without it'}
          </Chip>
          <span className="text-muted-foreground">{d.reason}</span>
        </li>
      ))}
    </ul>
  )
}

function Preview({ p, on }: { p: SwitchPreview; on: boolean }) {
  const stops = [...p.runs.map((r) => `${r} (container)`), ...p.units.map((u) => `${u} (unit)`)]
  return (
    <div className="flex flex-col gap-2 rounded-xl border border-hairline px-4 py-3 text-[0.8rem]">
      <span>
        {on ? 'Starts' : 'Stops'}:{' '}
        {stops.length === 0 ? (
          <span className={CELL_QUIET}>nothing it runs</span>
        ) : (
          stops.join(', ')
        )}
      </span>
      {p.blocking.length > 0 && (
        <span className="text-danger">
          Refused: {p.blocking.map((d) => d.module).join(', ')} cannot stay on without it. Switch
          those off first, or keep this on.
        </span>
      )}
      {p.degrading.length > 0 && (
        <span>
          Keeps running without it: {p.degrading.map((d) => `${d.module} (${d.reason})`).join('; ')}
        </span>
      )}
      <span className={CELL_QUIET}>
        Predicted from the modules' manifests. What Apply restarts is its own report, after it runs.
      </span>
    </div>
  )
}

function RoleRow({
  name,
  roles,
  switches,
}: {
  name: string
  roles: Roles
  switches: ModuleSwitch[]
}) {
  const role = roles.roles[name]
  const [asked, setAsked] = useState<boolean | null>(null)
  const { run, busy, error } = useAction()
  if (role === undefined) return null
  const found = providerOf(role, roles.modules)
  const sw = found === null ? undefined : switches.find((s) => s.id === found.id)
  const running = sw?.running ?? found?.provider.enabled ?? false
  const desired = sw?.desired ?? running
  const switchable = found !== null && sw !== undefined && !sw.structural && !role.required
  const preview = found === null || asked === null ? null : switchPreview(found.provider, asked)

  return (
    <li className={ROW}>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <Mono className="text-foreground">{name}</Mono>
        <span className="text-muted-foreground text-[0.8rem]">
          {found === null ? 'no provider' : found.provider.name}
        </span>
        <Chip tone={running ? 'ok' : 'muted'}>{running ? 'on' : 'off'}</Chip>
        {desired !== running && (
          <Chip tone="warn">{desired ? 'on after Apply' : 'off after Apply'}</Chip>
        )}
        {role.required && <Chip tone="info">required</Chip>}
        {sw?.structural === true && <Chip tone="info">always on</Chip>}
        {switchable && asked === null && (
          <Button
            size="sm"
            variant="outline"
            className="ml-auto"
            onClick={() => setAsked(!desired)}
          >
            {desired ? 'Switch off…' : 'Switch on…'}
          </Button>
        )}
      </div>
      <Dependents
        list={role.consumers.length > 0 ? role.consumers : (found?.provider.dependents ?? [])}
      />
      {preview !== null && asked !== null && found !== null && (
        <>
          <Preview p={preview} on={asked} />
          <div className="flex gap-2">
            <Button
              size="sm"
              disabled={preview.refused || busy}
              onClick={() =>
                run(async () => {
                  await setModuleEnabledFn({ data: { id: found.id, enabled: asked } })
                  setAsked(null)
                })
              }
            >
              Add to the draft
            </Button>
            <Button size="sm" variant="outline" disabled={busy} onClick={() => setAsked(null)}>
              Cancel
            </Button>
            {error !== null && <span className="text-[0.8rem] text-danger">{error}</span>}
          </div>
        </>
      )}
    </li>
  )
}

export function Infrastructure({ roles, switches }: { roles: Roles; switches: ModuleSwitch[] }) {
  const names = Object.keys(roles.roles).sort()
  return (
    <div className={SECTIONS}>
      <Section
        title="Roles"
        description="Each job the box does for its apps, who does it, and what depends on it."
        aside={<>{String(names.length)} roles</>}
        body={
          <ul className="m-0 list-none p-0">
            {names.map((n) => (
              <RoleRow key={n} name={n} roles={roles} switches={switches} />
            ))}
          </ul>
        }
      >
        <p className={NOTE}>
          A role with a dependent that cannot run without it has no switch. Switching an optional
          one says first what stops and what depends on it; it lands with the next Apply, like any
          module switch.
        </p>
      </Section>
    </div>
  )
}

export function Accounts({ accounts }: { accounts: AccountsData }) {
  const ids = Object.keys(accounts.accounts).sort()
  return (
    <div className={SECTIONS}>
      <Section
        title="Accounts"
        description="The third-party accounts this box holds a credential for, and what uses each."
        body={
          <ul className="m-0 list-none p-0">
            {ids.map((id) => {
              const a = accounts.accounts[id]
              if (a === undefined) return null
              return (
                <li key={id} className={cn(ROW)}>
                  <div className="flex flex-wrap items-center gap-x-3">
                    <span className="text-foreground">{a.label}</span>
                    {a.settings !== null && (
                      <Link
                        className="ml-auto text-[0.8rem] underline"
                        to="/settings"
                        search={{ tab: a.settings }}
                      >
                        Replace the credential
                      </Link>
                    )}
                  </div>
                  {a.users.length === 0 ? (
                    <span className={CELL_QUIET}>Nothing on this box uses it.</span>
                  ) : (
                    <span className="flex flex-wrap gap-2 text-[0.8rem]">
                      {a.users.map((u) => (
                        <Mono key={u}>{u}</Mono>
                      ))}
                    </span>
                  )}
                </li>
              )
            })}
          </ul>
        }
      >
        <p className={NOTE}>
          An account is a credential in the vault, never a module: nothing switches it on. What uses
          it is read from where the box's files use its secret. Its value is never shown.
        </p>
      </Section>
    </div>
  )
}
