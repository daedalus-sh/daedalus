import { createFileRoute } from '@tanstack/react-router'
import { useState } from 'react'
import { useSession } from '../components/access/frame'
import { AddButton } from '../components/access/people'
import { HAS_SESSION } from '../components/in-browser'
import { later } from '../components/later'
import { Measure } from '../components/page'
import { ServerPage } from '../components/parts'
import { PlaceHead } from '../components/place-head'
import { BESIDE } from '../components/settings/parts'
import { SiteDiff } from '../components/settings/site-diff'
import { useGithubLanding } from '../components/settings/use-github-landing'
import type { GithubCallbackNotice } from '../core/settings/types'
import { known } from '../lib/known'
import { placeOf } from '../lib/places'
import { SETTINGS_TABS, type SettingsTab } from '../lib/settings-tabs'
import { fetchCatalog } from '../server/catalog'
import { fetchNetworkDraft, fetchNetworkEffective } from '../server/connectivity'
import { fetchAccounts, fetchRoles } from '../server/infrastructure'
import { fetchModuleSwitches } from '../server/modules'
import { fetchDates } from '../server/runs'
import {
  fetchBoxSettings,
  fetchGithubAppStatus,
  fetchIntegrationStatus,
  fetchMcpTokens,
  fetchTheme,
  fetchTimezones,
  fetchZones,
} from '../server/settings'
import { fetchSiteEdit, fetchSiteState } from '../server/site'

const SettingsTabBody = later(() => import('../components/settings/tab-body'), 'SettingsTabBody')

// Settings — what this box IS, as opposed to what it runs.
//
// Each section shows what reaches the container — env bound by daedalus.nix,
// the /export domains, the host snapshots — and says where it read it from.
// Nothing here is guessed. The site/site.json fields core/site/index.ts's
// EDITABLE list names are editable — what nix builds from, plus a few the
// host agents read at Apply time; an edit is a stored draft
// against the committed file, shown as `pending` beside the row, and the
// Apply bar at the foot is what writes the file and rebuilds. Everything else
// is read-only.
//
// The dividing line every section on this page has to respect: a setting the
// NixOS side consumes belongs in the site repository, where changing it is a
// commit and a rebuild. A setting it does not — the theme, and every UI
// preference after it — belongs in Postgres, where changing it is an UPDATE
// and nothing rebuilds. Appearance is the second kind, so it saves on click
// with no Apply bar. What is asked of the devices is Devices' own.
//
// Two things that look like settings are not on this page, on purpose. The
// person — the Pocket ID account — is /profile, reached from the account
// menu: everything here is about the machine, and a person filed among its
// network and accounts read as one more property of it. And what the
// box RUNS — the NixOS release, its support window, the channel — is on
// Server › Updates beside the engine's pin, with the other things that move.
//
// Where each tab stands in the interface is lib/places.ts: several are pages of Devices or Server.

const isTab = (v: unknown): v is SettingsTab => SETTINGS_TABS.includes(v as SettingsTab)

/** `integrations` is in the setup and callback addresses GitHub holds for the App. */
const tabOf = (v: unknown): SettingsTab | undefined =>
  v === 'integrations' ? 'accounts' : isTab(v) ? v : undefined

export const Route = createFileRoute('/settings')({
  // The sub-tab is in the URL for the same reason the category pages put it
  // there: it survives a refresh, it can be linked, and it renders on the
  // server.
  validateSearch: (
    search: Record<string, unknown>,
  ): {
    tab?: SettingsTab
    github?: Exclude<GithubCallbackNotice['github'], 'installed'>
    reason?: string
    setup_action?: 'install' | 'update'
    section?: 'inbound' | 'outbound'
  } => ({
    tab: tabOf(search.tab),
    // What /settings/github/callback redirected with. Read once, then dropped.
    github:
      search.github === 'created' || search.github === 'pending' || search.github === 'failed'
        ? search.github
        : undefined,
    // A code, never text: anything not shaped like one is dropped here, and
    // the tab maps the rest to its own sentences.
    reason:
      typeof search.reason === 'string' && /^[a-z-]{1,40}$/.test(search.reason)
        ? search.reason
        : undefined,
    // GitHub's setup URL after an install: `?installation_id=…&setup_action=`.
    // Only the action is read. The id is not — a link can carry any id — and
    // the host's minter finds the installation by itself.
    setup_action:
      search.setup_action === 'install' || search.setup_action === 'update'
        ? search.setup_action
        : undefined,
    // Network's Inbound and Outbound (wave 6.6.5); anything else is its addresses.
    section:
      search.section === 'inbound' || search.section === 'outbound' ? search.section : undefined,
  }),
  loaderDeps: ({ search }) => ({ tab: search.tab }),
  // The facts are awaited: files and one database row, no upstream to wait
  // on. So is the site edit (two file reads and a row). Awaited from this browser's
  // memory past the first visit (lib/known.ts) — the forms are drawn from
  // them, and a tab that waited on nine round trips to draw a form was the
  // slowest click in the app — and read fresh when a save invalidates.
  // The integration checks are not awaited at all: they ask Cloudflare and
  // GitHub, so they stream in behind the page, and only for the tab that
  // shows them.
  loader: async ({ deps }) => {
    const general = !isTab(deps.tab) || deps.tab === 'general'
    const [theme, settings, edit, timezones, githubApp, mcpTokens, roles, accounts, catalog] =
      await Promise.all([
        known('settings/theme', fetchTheme),
        known('settings/box', fetchBoxSettings),
        known('settings/edit', fetchSiteEdit),
        // A file read; only General has the picker.
        general ? known('settings/timezones', fetchTimezones) : Promise.resolve<string[]>([]),
        // Two file reads and a row, for the tab that shows it.
        deps.tab === 'accounts'
          ? known('settings/github', fetchGithubAppStatus)
          : Promise.resolve(null),
        // One indexed table read, and only for the tab that lists them.
        deps.tab === 'developer' ? known('settings/mcp', fetchMcpTokens) : Promise.resolve([]),
        // The controller's reads of the manifests (wave 6.6.4): null from Node,
        // which hides Infrastructure, and Accounts' "Used by" rows, until
        // `roles.list` and `accounts.list` run in Rust.
        known('settings/roles', fetchRoles),
        known('settings/accounts', fetchAccounts),
        // The catalog's entries, for Infrastructure's Other modules (what the
        // catalog does not switch): one export read on the controller.
        deps.tab === 'infrastructure' ? known('catalog', fetchCatalog) : Promise.resolve(null),
      ])
    return {
      theme,
      settings,
      edit,
      timezones,
      githubApp,
      mcpTokens,
      roles,
      accounts,
      catalog,
      // Four export reads and the site draft, for the tabs that draw the switches.
      modules:
        deps.tab === 'infrastructure' || deps.tab === 'network' ? fetchModuleSwitches() : null,
      // The controller's effective network record (wave 6.6.5): null from Node,
      // which hides Inbound and Outbound until `network.effective` runs in Rust.
      net: deps.tab === 'network' ? fetchNetworkEffective() : null,
      // The draft's network edits (wave 6.6.5), for Outbound's choices.
      netDraft: deps.tab === 'network' ? fetchNetworkDraft() : null,
      // The zone list asks Cloudflare, so it streams in behind the tab like the
      // integration checks.
      zones: general ? fetchZones() : null,
      integrations: deps.tab === 'accounts' ? fetchIntegrationStatus() : null,
      // Asks the registry, the proxy and each account's issuer.
      dates: deps.tab === 'accounts' ? fetchDates() : null,
      // Deferred for the same reason: it renders site.json to hash it, for the
      // one tab that shows the answer.
      site: deps.tab === 'repository' ? fetchSiteState() : null,
    }
  },
  component: SettingsPage,
})

function SettingsPage() {
  const data = Route.useLoaderData()
  const { edit, githubApp } = data
  const search = Route.useSearch()
  const tab = search.tab ?? 'general'
  // Held here, above the GuardedAwait in the tab body that remounts the tab
  // when the live checks land (components/settings/use-github-landing.ts).
  const github = useGithubLanding(search, githubApp)

  const [adding, setAdding] = useState(false)
  const [me] = useSession(HAS_SESSION && tab === 'people')
  const owner = me?.state === 'signed-in' && me.role === 'owner'

  const page = `settings:${tab}`
  const body = (
    <>
      {/* One place for the bytes an Apply would write, whichever tab the
            edit was made on — the tabs show fields, this shows the file. */}
      <SiteDiff edit={edit} />
      <SettingsTabBody
        key={tab}
        tab={tab}
        section={search.section}
        data={data}
        github={github}
        adding={adding}
        onAdding={setAdding}
      />
    </>
  )
  // Two of these tabs are pages of the Server place, with its head and its width.
  if (placeOf(page)[0].id === 'server') return <ServerPage page={page}>{body}</ServerPage>
  return (
    <div className={BESIDE}>
      <PlaceHead
        page={page}
        aside={
          tab === 'people' && owner ? <AddButton onClick={() => setAdding(true)} /> : undefined
        }
      />
      <Measure className="flex flex-col gap-5 pb-24">{body}</Measure>
    </div>
  )
}
