import { asValidator, int, obj, oneOf, str, withMessage } from '../lib/contract/decode'
import { nodeIdField } from '../lib/contract/fields'
import { readFn } from './fn'

// The League tab's reads (core/league/read.ts): the live picture, polled
// every second while the tab is open, the kept games, one game rebuilt, and
// one key's whole body. Read-only: nothing here writes to a machine.

export const fetchLeagueLiveFn = readFn.handler(async () => {
  const { readLive } = await import('../core/league/read')
  return readLive()
})

export const fetchLeagueGamesFn = readFn.handler(async () => {
  const { readGames } = await import('../core/league/read')
  return readGames()
})

export const fetchLeagueGameFn = readFn
  .validator(asValidator(withMessage(obj({ gameId: int }), 'expected { gameId }')))
  .handler(async ({ data }) => {
    const { readGame } = await import('../core/league/read')
    return readGame(data.gameId)
  })

export const fetchLeagueKeyFn = readFn
  .validator(
    asValidator(
      withMessage(
        obj({ node: nodeIdField, kind: oneOf({ client: true, lcu: true, live: true }), key: str }),
        'expected { node, kind, key }',
      ),
    ),
  )
  .handler(async ({ data }) => {
    const { readKey } = await import('../core/league/read')
    return readKey(data.node, data.kind, data.key)
  })
