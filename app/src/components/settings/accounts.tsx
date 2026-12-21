import type { BoxSettings, IntegrationStatus } from '../../core/settings/types'
import type { SiteEdit } from '../../core/site'
import { mailAddressError } from '../../lib/site-fields'
import type { Accounts as AccountsData } from '../../server/infrastructure'
import { Ago, When } from '../ago'
import { CELL_QUIET } from '../table'
import { Identified, ReplaceToken, Token } from './cloudflare'
import { GithubApp, type GithubAppProps } from './github-app'
import { Installations } from './installations'
import {
  Band,
  ExtLink,
  Mono,
  NOTE,
  Pending,
  SECTIONS,
  Section,
  Stack,
  Unset,
  Value,
} from './shared'
import { SiteText, SiteUnwritten } from './site-fields'
import { Vercel } from './vercel'

// Settings › Accounts (waves 6.6.4 and 6.6.7): each third-party account the
// box holds a credential for, what uses it, and the form that replaces it.
// The old Settings › Integrations was folded in here by 6.6.7: its four
// sections are this tab's, in the order a request travels — the edge, the
// source of the code, the mail that reports on it — and the two services on
// this box worth a link close it.
//
// Three kinds of fact side by side: what is CONFIGURED (ids and whether a
// credential is present — known at once, from env), what USES each account
// (the controller's `accounts.list`, read from where the box's files use its
// secret, null while the controller does not answer), and whether it WORKS
// (asked of the service — deferred, cached five minutes). `status` is null
// while the last kind is in flight, and each live cell draws a skeleton
// rather than the section waiting as a whole.
//
// The two mail addresses are the only editable rows: nix sources them from
// site.json. The ids and tokens are not — the ids are read from the running
// configuration, the tokens live in the secret tree. The GitHub App is created
// from here, but what it writes goes through its own Apply.
//
// The machinery behind the credentials lives beside this file, one module per
// thing that can be changed: ./cloudflare (the token), ./github-app (the App,
// from creation to installation), ./github-paste-key (its recovery form) and
// ./vercel (its token). What stays here is the layout.

export type { GithubAppProps }

/** What on this box uses one account: its modules and stacks, never its value. */
function UsedBy({ accounts, id }: { accounts: AccountsData | null; id: string }) {
  if (accounts === null) return <Pending />
  const users = accounts.accounts[id]?.users ?? []
  if (users.length === 0) return <span className={CELL_QUIET}>nothing on this box</span>
  return (
    <span className="flex flex-wrap gap-2 text-[0.8rem]">
      {users.map((u) => (
        <Mono key={u}>{u}</Mono>
      ))}
    </span>
  )
}

export function Accounts({
  settings,
  status,
  accounts,
  edit,
  github,
}: {
  settings: BoxSettings['integrations']
  status: IntegrationStatus | null
  accounts: AccountsData | null
  edit: SiteEdit
  github: GithubAppProps
}) {
  const cf = settings.cloudflare
  const gh = settings.github
  return (
    <div className={SECTIONS}>
      <SiteUnwritten edit={edit} />

      <Section
        title="Cloudflare"
        icon="/icon-cloudflare.svg"
        description="The zone every hostname lives in, the tunnel public traffic arrives through, and the one token that drives both."
        rows={[
          { k: 'Account', v: <Value v={cf.accountId} /> },
          {
            k: 'Zone',
            v: (
              <Identified
                id={cf.zoneId}
                live={status === null ? undefined : status.cloudflare.zone}
                needs="Zone › Zone › Read"
              />
            ),
          },
          {
            k: 'Tunnel',
            v: (
              <Identified
                id={cf.tunnelId}
                live={status === null ? undefined : status.cloudflare.tunnel}
                needs="Account › Cloudflare One Connector: cloudflared › Read"
              />
            ),
          },
          {
            k: 'API token',
            v: (
              <Token
                configured={cf.tokenConfigured}
                check={status === null ? undefined : status.cloudflare.token}
              />
            ),
          },
          { k: 'Used by', v: <UsedBy accounts={accounts} id="cloudflare" /> },
        ]}
      >
        <ReplaceToken />
        <p className={NOTE}>
          One token does all of it: Zone › Zone › Read and Zone › DNS › Edit for the certificate,
          the tunnel's records, the dynamic address and the domain picker, and Account › Cloudflare
          One Connector: cloudflared › Read for the tunnel. The zone and tunnel names are read with
          it, which is what proves the scope rather than just the token.
        </p>
      </Section>

      <Section
        title="GitHub"
        icon="/icon-github.svg"
        mono
        description="Where the app repos live, and every account the box’s App may read."
        rows={[
          {
            k: 'Owner',
            v:
              gh.owner === '' ? (
                <Unset />
              ) : (
                <ExtLink href={`https://github.com/${gh.owner}`}>{gh.owner}</ExtLink>
              ),
          },
          { k: 'Used by', v: <UsedBy accounts={accounts} id="github" /> },
        ]}
        body={
          status === null ? (
            <Band>
              <Pending />
            </Band>
          ) : (
            <Installations
              list={status.installations}
              settingsUrl={github.app?.settingsUrl ?? null}
              installUrl={github.app?.installUrl ?? null}
            />
          )
        }
      />

      <GithubApp {...github} />

      <Vercel
        configured={settings.vercel.tokenConfigured}
        status={status === null ? null : status.vercel}
        usedBy={<UsedBy accounts={accounts} id="vercel" />}
      />

      <OtherAccounts accounts={accounts} />

      <Section
        title="Mail relay"
        icon="/icon-gmail.svg"
        description="Every alert and failure mail on the box leaves through one Gmail relay."
        rows={[
          {
            k: 'Sender',
            v: (
              <SiteText
                edit={edit}
                field="mail.sender"
                label="Sender"
                validate={mailAddressError}
                className="w-[22rem]"
              />
            ),
          },
          {
            k: 'Alerts to',
            v: (
              <SiteText
                edit={edit}
                field="mail.alertTo"
                label="Alerts to"
                validate={mailAddressError}
                className="w-[22rem]"
              />
            ),
          },
          {
            k: 'Last send',
            v:
              status === null ? (
                <Pending />
              ) : status.mail.lastSentAt === null ? (
                <Unset label="nothing in the last 30 days" />
              ) : (
                <Stack>
                  <Mono>{<When at={status.mail.lastSentAt} />}</Mono>
                  {status.mail.lastRecipient !== null && (
                    <span className="text-[0.78rem] text-subdued">
                      to {status.mail.lastRecipient}
                    </span>
                  )}
                </Stack>
              ),
          },
        ]}
      />

      <Section
        title="On this box"
        rows={[
          {
            k: 'Image registry',
            v:
              settings.registryUrl === '' ? (
                <Unset />
              ) : (
                <AppLink icon="/icon-zot.png" href={settings.registryUrl} />
              ),
          },
          {
            k: 'Grafana',
            v:
              settings.grafanaUrl === '' ? (
                <Unset />
              ) : (
                <AppLink icon="/icon-grafana.svg" href={settings.grafanaUrl} />
              ),
          },
        ]}
      />

      <p className={NOTE}>
        An account is a credential in the vault, never a module: nothing switches it on. What uses
        it is read from where the box's files use its secret. Its value is never shown.
        {status !== null && (
          <>
            {' '}
            Checked <Ago at={status.checkedAt} />; each service is asked at most every five minutes.
          </>
        )}
      </p>
    </div>
  )
}

/** The accounts drawn above with their own forms. */
const KNOWN = new Set(['cloudflare', 'github', 'vercel'])

/**
 * Any other account the host's files declare (`fleet.accounts`): its name and
 * what uses it. Its credential is a vault file, replaced the way the host's
 * own files say; this tab has no form for it.
 */
function OtherAccounts({ accounts }: { accounts: AccountsData | null }) {
  if (accounts === null) return null
  const ids = Object.keys(accounts.accounts)
    .filter((id) => !KNOWN.has(id))
    .sort()
  if (ids.length === 0) return null
  return (
    <Section
      title="Other accounts"
      description="The other third-party accounts this box holds a credential for, and what uses each."
      rows={ids.map((id) => ({
        k: accounts.accounts[id]?.label ?? id,
        v: <UsedBy accounts={accounts} id={id} />,
      }))}
    />
  )
}

/** A link to one of the box's own services, beside that service's mark. */
function AppLink({ icon, href }: { icon: string; href: string }) {
  return (
    <span className="inline-flex items-center gap-2">
      <img src={icon} alt="" width={16} height={16} className="size-4 flex-none object-contain" />
      <ExtLink href={href} />
    </span>
  )
}
