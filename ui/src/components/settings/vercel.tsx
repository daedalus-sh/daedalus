import type { ReactNode } from 'react'
import type { VercelStatus } from '../../core/settings/types'
import { vercelTokenShapeError } from '../../lib/vercel-token'
import { replaceVercelTokenFn } from '../../server/settings'
import { SidePanel } from '../parts/panel'
import { TokenState } from './account-bits'
import { Out } from './parts'
import { NOTE_SHOWN, Pending } from './shared'
import { PanelFacts } from './side-panel'
import { TokenButton, tokenEnd } from './token-form'

export function VercelPanel({
  face,
  configured,
  status,
  users,
  onClose,
  onStep,
}: {
  face: ReactNode
  configured: boolean
  status: VercelStatus | undefined
  users: ReactNode
  onClose: () => void
  onStep: (by: 1 | -1) => void
}) {
  return (
    <SidePanel
      over="Account"
      face={face}
      title="Vercel"
      state="Shows the sites you have there"
      onClose={onClose}
      onStep={onStep}
      actions={
        <TokenButton
          opener={configured ? 'Replace the token' : 'Add a token'}
          main={!configured}
          title={configured ? 'New Vercel token' : 'Connect Vercel'}
          label="Token"
          shapeError={vercelTokenShapeError}
          apply={(token) => replaceVercelTokenFn({ data: { token } })}
          said={(v) => `It works, as ${v.user}. Daedalus starts again with it.`}
        >
          Make one at <Out href="https://vercel.com/account/settings/tokens">vercel.com</Out>, for
          the team that has the sites, with a last day. It is tried there first, then sealed in the
          vault and applied.
        </TokenButton>
      }
    >
      <PanelFacts
        rows={[
          { k: 'Token', v: <TokenState configured={configured} check={status?.token} /> },
          ...tokenEnd(configured, status?.token),
          ...(status?.user == null ? [] : [{ k: 'Signed in as', v: status.user }]),
          {
            k: 'Reads',
            v: !configured ? (
              'Nothing yet'
            ) : status === undefined ? (
              <Pending />
            ) : status.scopes.length === 0 ? (
              'Nothing'
            ) : (
              status.scopes.join(', ')
            ),
          },
          { k: 'Used by', v: users },
        ]}
      />
      <p className={`${NOTE_SHOWN} mt-6`}>
        It shows each site beside the apps at home: its addresses, versions, visits and firewall. It
        only ever reads, though Vercel has no token that can only read.
      </p>
    </SidePanel>
  )
}
