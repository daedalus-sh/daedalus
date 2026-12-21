import { servedByController } from '../host/controller-served'
import { asValidator, int, nstr, obj, oneOf, str, withMessage } from '../lib/contract/decode'
import { nodeIdField } from '../lib/contract/fields'
import { readFn } from './fn'

// The League tab's reads: the live picture, the kept games, one game
// rebuilt, one key's whole body and a machine's newest picture of the game.
// Served by the controller since wave 6.3.6 (./controller-served.ts).

type Read = typeof import('../core/league/read')

export const fetchLeagueLiveFn = readFn.handler(
  async (): Promise<Awaited<ReturnType<Read['readLive']>>> => servedByController('league.now'),
)

export const fetchLeagueGamesFn = readFn.handler(
  async (): Promise<Awaited<ReturnType<Read['readGames']>>> => servedByController('league.history'),
)

export const fetchLeagueGameFn = readFn
  .validator(asValidator(withMessage(obj({ gameId: int }), 'expected { gameId }')))
  .handler(
    async (): Promise<Awaited<ReturnType<Read['readGame']>>> => servedByController('league.match'),
  )

export const fetchLeagueKeyFn = readFn
  .validator(
    asValidator(
      withMessage(
        obj({ node: nodeIdField, kind: oneOf({ client: true, lcu: true, live: true }), key: str }),
        'expected { node, kind, key }',
      ),
    ),
  )
  .handler(
    async (): Promise<Awaited<ReturnType<Read['readKey']>>> =>
      servedByController('league.league_key'),
  )

/**
 * A machine's newest picture of the game, as a data URL — or null when it is
 * still the one taken at `since`.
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
  .handler(
    async (): Promise<{ at: string; width: number; height: number; src: string } | null> =>
      servedByController('league.screen'),
  )
