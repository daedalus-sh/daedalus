import { useState } from 'react'
import type { BoxSettings, IntegrationStatus, ZoneList } from '../../core/settings/types'
import type { SiteEdit, SiteState } from '../../core/site'
import type { MachinesData } from '../../lib/dashboard/machines'
import type { McpTokenRow } from '../../lib/mcp'
import type { ModuleSwitch } from '../../lib/module-switch'
import type {
  Accounts as AccountsData,
  Catalog,
  EndingList,
  NetworkDraft,
  NetworkEffective,
  Placement,
  Roles,
} from '../../lib/operation-types'
import type { ThemeChoice } from '../../lib/theme'
import { GuardedAwait } from '../error'
import { BoardsSkeleton } from '../skeleton'
import { useAction } from '../use-action'
import { Accounts } from './accounts'
import { Appearance } from './appearance'
import { Developer } from './developer'
import { Features } from './features'
import { General } from './general'
import type { GithubAppProps } from './github-app'
import { Infrastructure } from './infrastructure'
import { Machines } from './machines'
import { MaybeAwait } from './maybe-await'
import { Network } from './network'
import { NetworkSections } from './network-routes'
import { PeoplePage } from './people'
import { Repository } from './repository'
import { NOTE_SHOWN } from './shared'

// The body of the Settings tab that is showing, drawn from what the route's
// loader read. Several tabs have one part that streams in behind the page (the
// zones, the live integration checks, the site digests): those tabs draw first
// with that part null, then again once it lands — MaybeAwait is that pattern.
// Machines and Infrastructure have nothing to draw without theirs, so they
// wait behind a skeleton instead.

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
  dates: Promise<EndingList> | null
  catalog: Catalog | null
  net: Promise<NetworkEffective | null> | null
  placement: Promise<Placement | null> | null
}

export function SettingsTabBody({
  tab,
  section,
  data,
  github,
  adding,
  onAdding,
}: {
  tab: string
  section?: 'inbound' | 'outbound' | undefined
  data: SettingsTabData
  github: GithubAppProps
  /** Settings › People: its Add dialog, whose button stands in the page's head. */
  adding: boolean
  onAdding: (open: boolean) => void
}) {
  const { theme, settings, edit, timezones, mcpTokens } = data
  const { run, busy: pending } = useAction()
  // The choice is held here as well as in the loader so a click repaints the
  // page immediately. The save is what makes it durable; the router
  // invalidation below is what makes the SERVER agree, which matters because
  // the palette is server-rendered into the document head.
  const [choice, setChoice] = useState(theme)
  // Held here: the live answers draw the accounts again when they land.
  const [account, setAccount] = useState<string | null>(github.notice === null ? null : 'github')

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
      {tab === 'people' && <PeoplePage adding={adding} onAdding={onAdding} />}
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
          {(rows) =>
            data.roles !== null && (
              <Infrastructure roles={data.roles} switches={rows} catalog={data.catalog} />
            )
          }
        </GuardedAwait>
      )}
      {tab === 'accounts' && (
        <MaybeAwait
          resetKey={tab}
          slot="integrations"
          promise={data.integrations}
          render={(status) => (
            <Accounts
              settings={settings.integrations}
              status={status}
              accounts={data.accounts}
              dates={data.dates}
              open={account}
              onOpen={setAccount}
              edit={edit}
              github={github}
            />
          )}
        />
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
