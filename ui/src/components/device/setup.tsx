import { Link } from '@tanstack/react-router'
import { client } from '../../lib/client'
import { fetchInventoryFn } from '../../server/machines'
import { SetUp } from '../set-up'
import { deviceTo } from '../shell/open'
import { denied, deniedWords } from './allowed'
import type { View } from './view'

/** What a computer has set up: from its own service here, else through the server, if its owner lets it. */
export function Setup({ v: { d, here } }: { v: View }) {
  const own = here === null ? null : client.computer
  const label = denied(d.status, 'inventory')
  return (
    <SetUp
      look={() => own?.inventory() ?? fetchInventoryFn({ data: { id: d.node.id } })}
      off={
        here !== null ? (
          <>
            {`Nobody may see this yet. Switch on “${label ?? 'Show what is set up on it'}” in `}
            <Link {...deviceTo(null, 'settings')} className="font-medium">
              Settings
            </Link>
            .
          </>
        ) : label === null ? (
          'Not allowed there. Its owner can allow it on the computer itself.'
        ) : (
          deniedWords(label, false)
        )
      }
    />
  )
}
