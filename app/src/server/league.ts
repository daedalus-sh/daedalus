import { asValidator, int, nstr, obj, oneOf, str, withMessage } from '../lib/contract/decode'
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

/**
 * A machine's newest picture of the game (core/league/screen.ts), as a data
 * URL — or null when it is still the one taken at `since`, so a page that
 * asks every few seconds moves the megabyte only when there is a new one.
 */
export const fetchLeagueScreenFn = readFn
  .validator(
    asValidator(
      withMessage(
        obj({ node: nodeIdField, since: nstr, game: oneOf({ game: true, aoe: true }) }),
        'expected { node, since, game }',
      ),
    ),
  )
  .handler(async ({ data }) => {
    const { screenSince } = await import('../core/league/screen')
    const s = screenSince(data.node, data.since, data.game)
    return s === null
      ? null
      : {
          at: s.at,
          width: s.width,
          height: s.height,
          src: `data:image/jpeg;base64,${s.data}`,
        }
  })
