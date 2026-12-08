import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import { gameIdOf, gameSummary, liveSummary, PHASE_KEYS } from './summary'

// riot-live-sample.json is Riot's own example of /liveclientdata/allgamedata
// (static.developer.riotgames.com/docs/lol/liveclientdata_sample.json).

const sample: unknown = JSON.parse(
  readFileSync(new URL('./riot-live-sample.json', import.meta.url), 'utf8'),
)

describe('league summaries', () => {
  it('reads Riot’s sample of the live game', () => {
    const s = liveSummary(sample)
    expect(s).not.toBeNull()
    expect(s?.gameTime).toBeTypeOf('number')
    const players = Object.values(s?.teams ?? {}).flatMap((t) => t.players)
    expect(players.length).toBeGreaterThan(0)
    expect(players.every((p) => p.champion !== '?')).toBe(true)
  })

  it('is null for what is not a game', () => {
    expect(liveSummary(null)).toBeNull()
    expect(liveSummary({ gameData: {} })).toBeNull()
  })

  it('takes the result from the end-of-game block', () => {
    const s = gameSummary(
      {},
      {
        eog: {
          gameId: 42,
          gameLength: 1800,
          gameMode: 'CLASSIC',
          localPlayer: {
            championName: 'Ahri',
            championId: 103,
            isWinningTeam: true,
            stats: {
              CHAMPIONS_KILLED: 7,
              NUM_DEATHS: 2,
              ASSISTS: 9,
              MINIONS_KILLED: 180,
              NEUTRAL_MINIONS_KILLED: 4,
              GOLD_EARNED: 12000,
            },
          },
        },
      },
    )
    expect(s).toMatchObject({
      champion: 'Ahri',
      result: 'win',
      kills: 7,
      cs: 184,
      gold: 12000,
      durationSecs: 1800,
    })
  })

  it('names the game a session is in', () => {
    expect(gameIdOf(PHASE_KEYS.gameflow, { gameData: { gameId: 7 } })).toBe(7)
    expect(gameIdOf(PHASE_KEYS.champSelect, { gameId: 0 })).toBeNull()
    expect(gameIdOf('/other', { gameId: 7 })).toBeNull()
  })
})
