import { ArrowUpRightIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import type {
  GithubAppState,
  GithubAppStatus,
  GithubCallbackNotice,
  InstallationStatus,
} from '../../core/settings/types'
import type { SiteGithubApp } from '../../core/site/file'
import { Ago, Until } from '../ago'
import { SidePanel } from '../parts/panel'
import { useNow } from '../poll'
import { Button } from '../ui/button'
import type { DotState } from '../viz'
import { AccountFace } from './account-bits'
import { CreateApp, PendingApply } from './github-app-steps'
import { CallbackNotice } from './github-notice'
import { PasteKey } from './github-paste-key'
import { Installations } from './installations'
import { StateWord } from './parts'
import { ExtLink, Mono, NOTE_SHOWN, Pending } from './shared'
import { PanelFacts, PanelPart } from './side-panel'

// GitHub, in its panel: this home's own GitHub App from its making to the accounts it reads. One state
// machine (`GithubAppStatus.state`: none, created, installed); the notice says how the last step went,
// and an App made but not applied is the state it can get stuck in. No secret ever reaches this page
// but the ones typed into its recovery form.

export type GithubAppProps = {
  app: GithubAppStatus | null
  notice: GithubCallbackNotice | null
  onDismissNotice: () => void
}

export const APP_STATE: Record<GithubAppState, { state: DotState; label: string }> = {
  none: { state: 'off', label: 'Not connected' },
  created: { state: 'warn', label: 'Not installed' },
  installed: { state: 'ok', label: 'Connected' },
  'installed-elsewhere': { state: 'warn', label: 'On another account' },
  'pending-apply': { state: 'warn', label: 'Waits for Apply' },
}

export function GithubPanel({
  app,
  notice,
  onDismissNotice,
  owner,
  installations,
  users,
  onClose,
  onStep,
}: GithubAppProps & {
  /** The account whose repositories are built. */
  owner: string
  installations: InstallationStatus[] | null
  users: ReactNode
  onClose: () => void
  onStep: (by: 1 | -1) => void
}) {
  const identity = app !== null && app.state !== 'none' ? app.identity : undefined
  return (
    <SidePanel
      over="Account"
      face={<AccountFace icon="/icon-github.svg" />}
      title="GitHub"
      state="Builds your apps, and reads their code"
      onClose={onClose}
      onStep={onStep}
      actions={
        app !== null && identity !== undefined ? (
          <>
            {app.state === 'created' && app.installUrl !== undefined && (
              <Button asChild>
                <a href={app.installUrl} target="_blank" rel="noreferrer">
                  Install on GitHub
                  <ArrowUpRightIcon />
                </a>
              </Button>
            )}
            {app.settingsUrl !== undefined && (
              <Button asChild variant="outline">
                <a href={app.settingsUrl} target="_blank" rel="noreferrer">
                  Its settings
                  <ArrowUpRightIcon />
                </a>
              </Button>
            )}
            <PasteKey settingsUrl={app.settingsUrl} />
          </>
        ) : undefined
      }
    >
      {notice !== null && <CallbackNotice notice={notice} app={app} onDismiss={onDismissNotice} />}
      {app !== null && app.state !== 'none' && app.pending !== undefined && (
        <PendingApply pending={app.pending} owner={app.owner} appsUrl={app.appsUrl} />
      )}
      {app !== null && app.state === 'none' && <CreateApp app={app} />}
      {app !== null && identity !== undefined && (
        <>
          <PanelFacts rows={appFacts(app, identity)} />
          <AppNote app={app} identity={identity} />
        </>
      )}
      <PanelPart>
        <PanelFacts
          rows={[
            {
              k: 'Your repositories',
              v:
                owner === '' ? (
                  'Not set'
                ) : (
                  <ExtLink href={`https://github.com/${owner}`}>{owner}</ExtLink>
                ),
            },
            { k: 'Used by', v: users },
          ]}
        />
      </PanelPart>
      <PanelPart title="On which accounts">
        {installations === null ? (
          <Pending />
        ) : (
          <Installations
            list={installations}
            settingsUrl={app?.settingsUrl ?? null}
            installUrl={app?.installUrl ?? null}
          />
        )}
      </PanelPart>
    </SidePanel>
  )
}

type Installation = NonNullable<GithubAppStatus['installation']>

/** What the App is and, once installed, where and how fresh its token is. */
function appFacts(app: GithubAppStatus, identity: SiteGithubApp): { k: string; v: ReactNode }[] {
  const inst = app.installation
  const installed = app.state === 'installed' || app.state === 'installed-elsewhere'
  return [
    {
      k: 'State',
      v: <StateWord state={APP_STATE[app.state].state}>{APP_STATE[app.state].label}</StateWord>,
    },
    { k: 'App', v: <ExtLink href={identity.htmlUrl}>{identity.slug}</ExtLink> },
    { k: 'App number', v: <Mono className="text-note">{String(identity.id)}</Mono> },
    { k: 'Client number', v: <Mono className="text-note">{identity.clientId}</Mono> },
    { k: 'Belongs to', v: identity.owner },
    ...(installed && inst !== undefined
      ? [
          {
            k: 'Installed on',
            v:
              inst.account === null ? (
                'Not known'
              ) : (
                <ExtLink href={`https://github.com/${inst.account.login}`}>
                  {inst.account.login}
                </ExtLink>
              ),
          },
          {
            k: 'It sees there',
            v:
              inst.repositorySelection === 'all'
                ? 'Every repository'
                : inst.repositorySelection === 'selected'
                  ? 'The ones you picked'
                  : 'Not known',
          },
          { k: 'Its token', v: <TokenFreshness installation={inst} /> },
        ]
      : []),
  ]
}

/** What the App's state asks for next. */
function AppNote({ app, identity }: { app: GithubAppStatus; identity: SiteGithubApp }) {
  const inst = app.installation
  const says =
    app.state === 'created'
      ? installNote(inst)
      : app.state === 'installed-elsewhere' && inst?.account != null
        ? `It is installed on ${inst.account.login}, but the server builds the repositories of ${identity.owner}. Install it on ${identity.owner} too.`
        : null
  return says === null ? null : <p className={`${NOTE_SHOWN} mt-4`}>{says}</p>
}

function installNote(inst: Installation | undefined): string {
  const pick = 'Install it and pick the repositories to build; more can be added later.'
  if (inst === undefined) return `${pick} It shows here once the server has asked for its token.`
  if (inst.state === 'error') return `${pick} The server says: ${inst.reason ?? 'error'}.`
  return pick
}

function TokenFreshness({ installation: i }: { installation: Installation }) {
  // Until the browser's own clock says, it reads as fresh: the server's could disagree.
  const now = useNow(false)
  const expires = i.expiresAt === null ? Number.NaN : Date.parse(i.expiresAt)
  if (!i.hasToken || !Number.isFinite(expires)) return <StateWord state="bad">None</StateWord>
  const left = now === null ? Number.POSITIVE_INFINITY : (expires - now) / 1000
  return (
    <>
      {left <= 0 ? (
        <StateWord state="bad">Ended</StateWord>
      ) : i.stale ? (
        <StateWord state="warn">Not renewed</StateWord>
      ) : null}
      {left > 0 && (
        <span className="block">
          Ends in <Until at={expires} />, renewed by itself
        </span>
      )}
      {i.mintedAt !== '' && (
        <span className="block text-note text-muted-foreground">
          Made <Ago at={i.mintedAt} />
        </span>
      )}
    </>
  )
}
