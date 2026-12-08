import { asValidator, int, literal, obj, str, withMessage } from '../lib/contract/decode'
import { adminFn, readFn } from './fn'

// The Age of Empires tab's reads (core/aoe/read.ts): the readers and the
// game being played, polled while the tab is open, the kept games, and one
// game analysed; and the one write, a name taught for an id the datasets do
// not know (core/aoe/catalogue.ts). Nothing here writes to a machine. The game's
// picture is the League tab's (server/league.ts `fetchLeagueScreenFn`): a
// machine has one newest picture, whichever game it shows.

export const fetchAoeLiveFn = readFn.handler(async () => {
  const { readLive } = await import('../core/aoe/read')
  return readLive()
})

export const fetchAoeGamesFn = readFn.handler(async () => {
  const { readGames } = await import('../core/aoe/read')
  return readGames()
})

export const fetchAoeGameFn = readFn
  .validator(asValidator(withMessage(obj({ key: str }), 'expected { key }')))
  .handler(async ({ data }) => {
    const { readGame } = await import('../core/aoe/read')
    return readGame(data.key)
  })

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
  .handler(async ({ data }) => {
    if (data.id < 0 || data.name.length > 80) throw new Error('an id and a name up to 80 letters')
    const { teach } = await import('../core/aoe/catalogue')
    await teach(data.kind, data.id, data.name)
    return { ok: true as const }
  })
