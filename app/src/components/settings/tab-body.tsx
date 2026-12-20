import { type ReactNode, useState } from 'react'
import type { BoxSettings, IntegrationStatus, ZoneList } from '../../core/settings/types'
import type { SiteEdit, SiteState } from '../../core/site'
import type { MachinesData } from '../../lib/dashboard/machines'
import type { McpTokenRow } from '../../lib/mcp'
import type { ModuleSwitch } from '../../lib/module-switch'
import type { ThemeChoice } from '../../lib/theme'
import type { NetworkDraft, NetworkEffective } from '../../server/connectivity'
import type { Accounts as AccountsData, Roles } from '../../server/infrastructure'
import type { Placement } from '../../server/placement'
import { GuardedAwait } from '../error'
import { BoardsSkeleton } from '../skeleton'
import { useAction } from '../use-action'
import { Appearance } from './appearance'
import { Developer } from './developer'
import { Features } from './features'
import { General } from './general'
import type { GithubAppProps } from './github-app'
import { Accounts, Infrastructure } from './infrastructure'
import { Integrations } from './integrations'
import { Machines } from './machines'
import { Modules } from './modules'
import { Network } from './network'
import { NetworkSections } from './network-routes'
import { Repository } from './repository'
import { NOTE_SHOWN } from './shared'
import { SignIn } from './sign-in'

// The body of the Settings tab that is showing, drawn from what the route's
// loader read. Several tabs have one part that streams in behind the page (the
// zones, the live integration checks, the site digests): those tabs draw first
// with that part null, then again once it lands — MaybeAwait is that pattern.
// Machines and Modules have nothing to draw without theirs, so they wait
// behind a skeleton instead.

type SettingsTabData = {
  theme: ThemeChoice
  settings: BoxSettings
  edit: SiteEdit
  timezones: string[]
  mcpTokens: McpTokenRow[]
  zones: Promise<ZoneList> | null
  netDraft: Promise<NetworkDraft> | null
  integrations: Promise<IntegrationStatus> | null
  site: Promise<SiteState> | null
  machines: Promise<MachinesData> | null
  modules: Promise<ModuleSwitch[]> | null
  roles: Roles | null
  accounts: AccountsData | null
  net: Promise<NetworkEffective | null> | null
  placement: Promise<Placement | null> | null
}

/**
 * A section drawn from a value that may still be streaming: with no promise
 * it is drawn once with null, and with one it is drawn with null until the
 * promise settles and then with the value — the same component either way,
 * so the page does not reflow when the value lands.
 */
function MaybeAwait<T>({
  resetKey,
  slot,
  promise,
  render,
}: {
  resetKey: string
  slot: string
  promise: Promise<T> | null
  render: (value: T | null) => ReactNode
}) {
  if (promise === null) return render(null)
  return (
    <GuardedAwait resetKey={resetKey} slot={slot} promise={promise} fallback={render(null)}>
      {(v) => render(v)}
    </GuardedAwait>
  )
}

export function SettingsTabBody({
  tab,
  section,
  data,
  github,
}: {
  tab: string
  section?: 'inbound' | 'outbound' | undefined
  data: SettingsTabData
  github: GithubAppProps
}) {
  const { theme, settings, edit, timezones, mcpTokens } = data
  const { run, busy: pending } = useAction()
  // The choice is held here as well as in the loader so a click repaints the
  // page immediately. The save is what makes it durable; the router
  // invalidation below is what makes the SERVER agree, which matters because
  // the palette is server-rendered into the document head.
  const [choice, setChoice] = useState(theme)

  return (
    <>
      {tab === 'general' && (
        <MaybeAwait
          resetKey={tab}
          slot="zones"
          promise={data.zones}
          render={(z) => (
            <General settings={settings} edit={edit} timezones={timezones} zones={z} />
          )}
        />
      )}
      {tab === 'network' && (
        <MaybeAwait
          resetKey={tab}
          slot="network"
          promise={data.net}
          render={(net) => (
            <NetworkSections
              section={net === null ? undefined : section}
              net={net}
              switches={data.modules}
              draft={data.netDraft}
              addresses={<Network settings={settings} edit={edit} />}
            />
          )}
        />
      )}
      {tab === 'sign-in' && <SignIn settings={settings} edit={edit} />}
      {tab === 'integrations' && (
        <MaybeAwait
          resetKey={tab}
          slot="integrations"
          promise={data.integrations}
          render={(status) => (
            <Integrations
              settings={settings.integrations}
              status={status}
              edit={edit}
              github={github}
            />
          )}
        />
      )}
      {tab === 'repository' && (
        <MaybeAwait
          resetKey={tab}
          slot="site"
          promise={data.site}
          render={(state) => <Repository settings={settings} site={state} edit={edit} />}
        />
      )}
      {tab === 'infrastructure' && data.roles !== null && data.modules !== null && (
        <GuardedAwait
          resetKey={tab}
          slot="modules"
          promise={data.modules}
          fallback={<BoardsSkeleton spans={[12]} />}
        >
          {(rows) => data.roles !== null && <Infrastructure roles={data.roles} switches={rows} />}
        </GuardedAwait>
      )}
      {tab === 'accounts' && data.accounts !== null && <Accounts accounts={data.accounts} />}
      {tab === 'modules' && data.modules !== null && (
        <GuardedAwait
          resetKey={tab}
          slot="modules"
          promise={data.modules}
          fallback={<BoardsSkeleton spans={[12, 12]} />}
        >
          {(rows) => <Modules rows={rows} />}
        </GuardedAwait>
      )}
      {tab === 'machines' && data.machines !== null && (
        <GuardedAwait
          resetKey={tab}
          slot="machines"
          promise={data.machines}
          fallback={<BoardsSkeleton spans={[12, 12, 12]} />}
        >
          {(d) => <Machines d={d} />}
        </GuardedAwait>
      )}
      {tab === 'features' && data.placement !== null && data.modules !== null && (
        <GuardedAwait
          resetKey={tab}
          slot="placement"
          promise={data.placement}
          fallback={<BoardsSkeleton spans={[12, 12]} />}
        >
          {(placement) =>
            placement === null ? (
              <p className={NOTE_SHOWN}>
                Features are read by the controller, which does not serve them yet on this box.
              </p>
            ) : (
              data.modules !== null && (
                <GuardedAwait
                  resetKey={tab}
                  slot="modules"
                  promise={data.modules}
                  fallback={<BoardsSkeleton spans={[12, 12]} />}
                >
                  {(rows) => (
                    <MaybeAwait
                      resetKey={tab}
                      slot="machines"
                      promise={data.machines}
                      render={(machines) => (
                        <Features placement={placement} switches={rows} machines={machines} />
                      )}
                    />
                  )}
                </GuardedAwait>
              )
            )
          }
        </GuardedAwait>
      )}
      {tab === 'appearance' && (
        <Appearance
          value={choice}
          saving={pending}
          onChange={(next) => {
            setChoice(next)
            run(async () => {
              const { saveTheme } = await import('../../server/settings')
              await saveTheme({ data: next })
            })
          }}
        />
      )}
      {tab === 'developer' && <Developer settings={settings} edit={edit} tokens={mcpTokens} />}
    </>
  )
}
