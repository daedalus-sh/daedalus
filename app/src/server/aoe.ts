import { servedByController } from '../host/controller-served'
import { asValidator, int, literal, obj, str, withMessage } from '../lib/contract/decode'
import { adminFn, readFn } from './fn'

// The Age of Empires tab: the readers and the game being played, the kept
// games, one game analysed, and a name taught for an id the datasets do not
// know. Served by the controller since wave 6.3.6 (./controller-served.ts).
// The game's picture is the League tab's (server/league.ts
// `fetchLeagueScreenFn`).

type Read = typeof import('../core/aoe/read')

export const fetchAoeLiveFn = readFn.handler(
  async (): Promise<Awaited<ReturnType<Read['readLive']>>> => servedByController('aoe.now'),
)

export const fetchAoeGamesFn = readFn.handler(
  async (): Promise<Awaited<ReturnType<Read['readGames']>>> => servedByController('aoe.history'),
)

export const fetchAoeGameFn = readFn
  .validator(asValidator(withMessage(obj({ key: str }), 'expected { key }')))
  .handler(
    async (): Promise<Awaited<ReturnType<Read['readGame']>>> => servedByController('aoe.match'),
  )

/** Say what an unknown id is ("tech 906"); an empty name forgets it. */
export const teachAoeNameFn = adminFn
  .validator(
    asValidator(
      withMessage(
        obj({ kind: literal('unit', 'building', 'tech', 'civ', 'map'), id: int, name: str }),
        'expected { kind, id, name }',
      ),
    ),
  )
  .handler(async (): Promise<{ ok: true }> => servedByController('aoe.name'))
