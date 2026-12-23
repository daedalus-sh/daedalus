import type { TokenCheck } from '../../core/settings/types'
import type { Accounts } from '../../lib/operation-types'
import { IconTile } from '../icon-tile'
import { StateWord } from './parts'
import { Pending } from './shared'

// What every account's row and panel say in the same way.

/** What uses one account: names, never its value. Null while the server has not said. */
export function usersOf(accounts: Accounts | null, id: string) {
  if (accounts === null) return <Pending />
  const users = accounts.accounts[id]?.users ?? []
  return users.length === 0 ? 'Nothing now' : users.join(', ')
}

/** How a token is, in a word. */
export function TokenState({
  configured,
  check,
}: {
  configured: boolean
  check: TokenCheck | undefined
}) {
  if (!configured) return <StateWord state="off">Not connected</StateWord>
  if (check === undefined) return <Pending className="w-20" />
  return check.ok ? (
    <StateWord state="ok">Works</StateWord>
  ) : (
    <StateWord state="bad">Not working</StateWord>
  )
}

export const AccountFace = ({ icon }: { icon: string }) => <IconTile src={icon} size={48} />
