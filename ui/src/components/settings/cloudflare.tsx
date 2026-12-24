import type { ReactNode } from 'react'
import type { BoxSettings, CloudflareStatus } from '../../core/settings/types'
import { tokenShapeError } from '../../lib/cloudflare-token'
import { replaceCloudflareTokenFn } from '../../server/settings'
import { SidePanel } from '../parts/panel'
import { AccountFace, TokenState } from './account-bits'
import { StateWord } from './parts'
import { Mono, Pending } from './shared'
import { PanelFacts, PanelPart } from './side-panel'
import { TokenButton, tokenEnd } from './token-form'

/** What the token must be allowed to do, by the names Cloudflare has for it. */
const NEEDS = [
  ['Zone › Zone › Read', 'finds your address'],
  ['Zone › DNS › Edit', 'names each app, the certificate and the public name'],
  ['Account › Cloudflare One Connector: cloudflared › Read', 'sees the tunnel'],
] as const

/** A thing at Cloudflare as its token reads it: its name and state, else the permission it lacks. */
function Live({
  id,
  live,
  needs,
  asked,
}: {
  id: string
  live: { name: string; status: string } | null | undefined
  needs: string
  /** The token itself works, so what it cannot read is a permission it lacks. */
  asked: boolean
}) {
  if (id === '') return 'Not set'
  if (live === undefined) return <Pending />
  if (live === null && !asked) return 'Not known'
  if (live === null)
    return (
      <>
        <StateWord state="warn">Cannot be read</StateWord>
        <span className="block text-note text-muted-foreground">The token lacks {needs}</span>
      </>
    )
  const good = live.status === 'active' || live.status === 'healthy'
  return (
    <span className="inline-flex flex-wrap items-center justify-end gap-x-3">
      {live.name}
      <StateWord state={good ? 'ok' : 'warn'}>
        {good ? 'Works' : live.status || 'Not known'}
      </StateWord>
    </span>
  )
}

export function CloudflarePanel({
  settings: cf,
  status,
  users,
  onClose,
  onStep,
}: {
  settings: BoxSettings['integrations']['cloudflare']
  status: CloudflareStatus | undefined
  users: ReactNode
  onClose: () => void
  onStep: (by: 1 | -1) => void
}) {
  const id = (v: string) => (v === '' ? 'Not set' : <Mono className="text-note">{v}</Mono>)
  return (
    <SidePanel
      over="Account"
      face={<AccountFace icon="/icon-cloudflare.svg" />}
      title="Cloudflare"
      state="Your address, and the way in from outside"
      onClose={onClose}
      onStep={onStep}
      actions={
        <TokenButton
          opener="Replace the token"
          title="New Cloudflare token"
          label="Token"
          shapeError={tokenShapeError}
          apply={(token) => replaceCloudflareTokenFn({ data: { token } })}
          said={(v) =>
            `It works and sees ${v.zones.join(', ')}. The server is taking it in now, and what uses it starts again.`
          }
        >
          It is tried at Cloudflare first: your address, a name written and taken away again, the
          tunnel. Then it is sealed in the vault and applied.
        </TokenButton>
      }
    >
      <PanelFacts
        rows={[
          { k: 'Token', v: <TokenState configured={cf.tokenConfigured} check={status?.token} /> },
          ...tokenEnd(cf.tokenConfigured, status?.token),
          {
            k: 'Address',
            v: (
              <Live
                id={cf.zoneId}
                live={status === undefined ? undefined : status.zone}
                needs={NEEDS[0][0]}
                asked={status?.token.ok === true}
              />
            ),
          },
          {
            k: 'Tunnel',
            v: (
              <Live
                id={cf.tunnelId}
                live={status === undefined ? undefined : status.tunnel}
                needs={NEEDS[2][0]}
                asked={status?.token.ok === true}
              />
            ),
          },
          { k: 'Used by', v: users },
        ]}
      />
      <PanelPart title="What the token may do">
        <ul className="m-0 list-none p-0">
          {NEEDS.map(([name, why]) => (
            <li key={name} className="border-border border-t py-2 text-ui first:border-t-0">
              {name}
              <span className="block text-muted-foreground">So it {why}</span>
            </li>
          ))}
        </ul>
      </PanelPart>
      <PanelPart title="Numbers at Cloudflare">
        <PanelFacts
          rows={[
            { k: 'Account', v: id(cf.accountId) },
            { k: 'Address', v: id(cf.zoneId) },
            { k: 'Tunnel', v: id(cf.tunnelId) },
          ]}
        />
      </PanelPart>
    </SidePanel>
  )
}
