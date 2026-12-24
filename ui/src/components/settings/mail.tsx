import type { IntegrationStatus } from '../../core/settings/types'
import type { SiteEdit } from '../../core/site'
import { mailAddressError } from '../../lib/site-fields'
import { Ago, DAY_TIME, LocalTime } from '../ago'
import { SidePanel } from '../parts/panel'
import { AccountFace } from './account-bits'
import { NOTE_SHOWN, Pending } from './shared'
import { PanelFacts, PanelPart } from './side-panel'
import { SiteText } from './site-fields'

// The mail relay: who the server's mail is from, who gets it, and the last one that went.

/** Why there is no last mail to name. */
function silence(status: IntegrationStatus) {
  switch (status.logState) {
    case 'pending':
      return 'Reading the log'
    case 'unavailable':
      return 'The log does not answer'
    case 'disabled':
      return 'No log is kept'
    default:
      return 'None in 30 days'
  }
}

export function mailState(status: IntegrationStatus | null) {
  if (status === null) return <Pending className="w-20" />
  if (status.mail.lastSentAt === null) return silence(status)
  return (
    <>
      Last one <Ago at={status.mail.lastSentAt} />
    </>
  )
}

export function MailPanel({
  edit,
  status,
  onClose,
  onStep,
}: {
  edit: SiteEdit
  status: IntegrationStatus | null
  onClose: () => void
  onStep: (by: 1 | -1) => void
}) {
  return (
    <SidePanel
      over="Account"
      face={<AccountFace icon="/icon-gmail.svg" />}
      title="Mail"
      state="Sends every alert, through Gmail"
      onClose={onClose}
      onStep={onStep}
    >
      <PanelFacts
        rows={[
          {
            k: 'Last one',
            v:
              status === null ? (
                <Pending />
              ) : status.mail.lastSentAt === null ? (
                silence(status)
              ) : (
                <LocalTime at={status.mail.lastSentAt} opts={DAY_TIME} />
              ),
          },
          ...(status?.mail.lastRecipient == null
            ? []
            : [{ k: 'It went to', v: status.mail.lastRecipient }]),
        ]}
      />
      <PanelPart title="From">
        <SiteText
          edit={edit}
          field="mail.sender"
          label="From"
          validate={mailAddressError}
          className="w-full"
        />
      </PanelPart>
      <PanelPart title="Alerts go to">
        <SiteText
          edit={edit}
          field="mail.alertTo"
          label="Alerts go to"
          validate={mailAddressError}
          className="w-full"
        />
      </PanelPart>
      <p className={`${NOTE_SHOWN} mt-4`}>A new address counts after Apply.</p>
    </SidePanel>
  )
}
