import { OutIcon } from '@daedalus/ui/components/out-icon'
import { Changelog } from '@daedalus/ui/components/release-notes'
import { LinkRow, ServiceHead, verdictOf } from '@daedalus/ui/components/service-head'
import { BESIDE } from '@daedalus/ui/components/settings/parts'
import { SignInCheck } from '@daedalus/ui/components/settings/sign-in-check'
import { Button } from '@daedalus/ui/components/ui/button'
import type { IdpData } from '@daedalus/ui/modules/home/data/signin'
import { AppsSection } from './idp-apps'
import { DeclaredSection, LogsSection, SigningInSection } from './idp-boards'
import { AccountsSection, DevicesSection, GroupsSection } from './idp-who'

/**
 * Pocket ID, what the apps ask who you are: how much it is used, who has an account and from what,
 * the apps that ask it, and whether it knows the same apps as the server does.
 */
export default function IdpView({ data: d }: { data: IdpData }) {
  const behind = d.gap.behind.length
  return (
    <div className={BESIDE}>
      <ServiceHead
        logo="/icon-pocket-id.svg"
        name="Pocket ID"
        version={d.version}
        verdict={verdictOf(d.gap)}
        compare={[
          {
            k: 'Newest',
            v: d.gap.latest,
            note:
              d.gap.latest === null
                ? 'GitHub did not answer'
                : behind === 0
                  ? 'This is what runs'
                  : `${String(behind)} ${behind === 1 ? 'version' : 'versions'} between them`,
          },
          {
            k: 'What runs',
            v: d.version,
            note: 'Read from its pinned version: it does not say its own',
          },
        ]}
        lede="One passkey opens every app for the day. There is no password to guess or steal."
        actions={
          <Button asChild size="sm" variant="outline">
            <a href={d.url} target="_blank" rel="noreferrer">
              Open Pocket ID <OutIcon />
            </a>
          </Button>
        }
      />
      <LinkRow
        links={[
          { label: 'Docs', href: 'https://pocket-id.org/docs/introduction' },
          { label: 'GitHub', href: 'https://github.com/pocket-id/pocket-id' },
        ]}
      />

      <div className="flex flex-col gap-11">
        <div className="border-border border-y">
          <SignInCheck issuer={d.url} />
        </div>
        <SigningInSection d={d} />
        <AccountsSection d={d} />
        <div className="grid grid-cols-2 gap-x-12 gap-y-11 max-[62.5rem]:grid-cols-1">
          <DevicesSection d={d} />
          <GroupsSection d={d} />
        </div>
        <AppsSection d={d} />
        <DeclaredSection d={d} />
        <Changelog gap={d.gap} />
        <LogsSection />
      </div>
    </div>
  )
}
