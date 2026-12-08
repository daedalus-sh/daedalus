import { McpServer } from '@modelcontextprotocol/sdk/server/mcp.js'
import { z } from 'zod'
import { VIEWS } from '../../core/league/picture'

// The League of Legends tools, as their own MCP server at /mcp/league.
//
// A second server rather than more tools on the control plane's: a game
// assistant is granted this one and holds nothing that can change the box.
// Every tool reads; none writes, so any live token may call them and there is
// no scope check to make. The door is host/mcp/http.ts, unchanged.
//
// ONE tool carries a game: league.now answers with everything known, the
// picture included when asked, because a reader beside a player has seconds
// and every extra call is a round trip the player waits through. The other
// three are for what a game does not need: a second look at the screen, and
// the games already played.
//
// What a tool answers with is computed here on the box (core/league/assist.ts
// and lib/league/): sums, words and a short list of what changed, never the
// client's raw frames. Compact JSON, since indentation is tokens a reader
// pays for on every call.
//
// The tools tell what the player's own client and screen show. They do not
// track what the game hides from the player (enemy cooldowns, enemy gold),
// which Riot's rules for third-party tools forbid.

const INSTRUCTIONS = `League of Legends, read from the player's own client on their PC. Read-only.

league.now is the one call, whatever the player is doing. In a game it answers with everything at once: the clock, \`alerts\` (the few things worth saying out loud now), the player, their lane opponent, the score, the main threat, both teams, objective timers, the shop's sums and what happened lately. In champion select it answers with the draft; otherwise with the account and recent form. Do not chain calls: one league.now per turn is enough.

Call it again as the game goes, passing the \`cursor\` it returned as \`since\`: \`happened\` then holds only what is new (kills, objectives, purchases, level 6/11/16).

To look at the game, add \`picture\` to the same call (minimap: where champions are; hud: the player's own ability bar and cooldowns; full: the whole screen). A picture is taken every 5 seconds and makes the answer heavier, so ask for one when the numbers are not enough, not on every call. league.screen is for a second view or a custom region.

Speed matters more than completeness: the player is mid-game. Answer in a sentence or two, lead with the alert or the decision, and skip what has not changed. \`shop\` is sums, not advice: offer a purchase as a suggestion the player confirms or corrects.

Never told here: enemy cooldowns and enemy gold. The game hides them and Riot forbids tracking them. Objective timers are computed from the season's rules and the game's own events; the in-game scoreboard is the authority. Item, spell and champion names are in the client's language.`

type Content = { type: 'text'; text: string } | { type: 'image'; data: string; mimeType: string }
type ToolResult = { content: Content[]; isError?: boolean }
type Shot = {
  picture: { width: number; height: number; data: string }
  ageSecs: number
  window: string
  view: string
}

const READ_ONLY = { readOnlyHint: true, openWorldHint: false } as const

const failed = (err: unknown): ToolResult => ({
  content: [{ type: 'text', text: err instanceof Error ? err.message : String(err) }],
  isError: true,
})

/** Compact JSON, and the picture after it when there is one. */
function reply(data: unknown, shot: Shot | null = null): ToolResult {
  if (shot === null) return { content: [{ type: 'text', text: JSON.stringify(data) }] }
  const { picture, ...about } = shot
  const sent = `${String(picture.width)}x${String(picture.height)}`
  return {
    content: [
      { type: 'text', text: JSON.stringify({ ...(data as object), picture: { ...about, sent } }) },
      { type: 'image', data: picture.data, mimeType: 'image/jpeg' },
    ],
  }
}

const assist = () => import('../../core/league/assist')

export function buildLeagueServer(): McpServer {
  const server = new McpServer({ name: 'league', version: '1' }, { instructions: INSTRUCTIONS })

  server.registerTool(
    'league.now',
    {
      title: 'Everything, right now',
      description:
        "The one call. In a game: clock, alerts worth saying now, the player (level, gold, CS a minute, health, abilities), their lane opponent, the score and item-value lead, the main threat, both teams (level, KDA, items, summoner spells, respawn), objective timers and buffs, the shop's sums (what the bag builds into and what is left to pay, what the enemy builds, the player's defences) and what happened lately in words. In champion select: the draft, whose turn it is and the player's own champions. Otherwise: the account, ranks and recent form. Pass the last `cursor` as `since` for only what is new; add `picture` to see the game in the same answer.",
      inputSchema: {
        since: z
          .number()
          .min(0)
          .optional()
          .describe(
            'The `cursor` of the previous answer: `happened` then holds only what came after.',
          ),
        window: z
          .number()
          .int()
          .min(5)
          .max(600)
          .optional()
          .describe('Without `since`: how many seconds back `happened` looks. Default 30.'),
        picture: z
          .enum(VIEWS)
          .optional()
          .describe(
            'Also return the newest picture of the game: minimap, hud (ability bar and cooldowns), scores, or full. Heavier; leave out unless looking is the point.',
          ),
        ask: z
          .array(z.string().min(2).max(60))
          .max(6)
          .optional()
          .describe(
            'Item names to price for the player, in English or the client\'s language ("Zhonya").',
          ),
      },
      annotations: READ_ONLY,
    },
    async ({ since, window, picture, ask }): Promise<ToolResult> => {
      try {
        const r = await (await assist()).now({
          since: since ?? null,
          window: window ?? null,
          ask: ask ?? [],
          picture: picture ?? null,
        })
        return reply(r.data, r.picture)
      } catch (err) {
        return failed(err)
      }
    },
  )

  server.registerTool(
    'league.screen',
    {
      title: 'The picture of the game',
      description:
        "The newest picture of the game window alone, with its age: for a second view after league.now, or any rectangle of the screen. `view`: full (scaled down), minimap and hud (at the screen's own resolution), scores. `region` cuts any other rectangle.",
      inputSchema: {
        view: z.enum(VIEWS).optional().describe('Default full.'),
        region: z
          .array(z.number().min(0).max(1))
          .length(4)
          .optional()
          .describe(
            'A rectangle in fractions of the window: [left, top, right, bottom]. Overrides `view`.',
          ),
      },
      annotations: READ_ONLY,
    },
    async ({ view, region }): Promise<ToolResult> => {
      try {
        const shot = await (await assist()).screen({
          view: view ?? 'full',
          region: region === undefined ? null : (region as [number, number, number, number]),
        })
        return shot === null
          ? reply({
              state:
                'No picture is kept. The agent takes one every 5 seconds while a game is on screen.',
            })
          : reply({}, shot)
      } catch (err) {
        return failed(err)
      }
    },
  )

  server.registerTool(
    'league.history',
    {
      title: 'Past games',
      description:
        'For between games. The kept games, newest first (champion, result, KDA, CS, minutes), and the form over the last 20: record, KDA, CS a minute, most-played champions. `gameId` opens one in league.match.',
      inputSchema: {
        limit: z.number().int().min(1).max(50).optional().describe('How many games. Default 10.'),
      },
      annotations: READ_ONLY,
    },
    async ({ limit }) => {
      try {
        return reply(await (await assist()).history({ limit: limit ?? 10 }))
      } catch (err) {
        return failed(err)
      }
    },
  )

  server.registerTool(
    'league.match',
    {
      title: 'One past game',
      description:
        "For between games. One finished game: both teams' final scoreboard (KDA, CS, gold, damage, vision), towers, dragons and barons, and for the last few games how the item-value lead and the kills moved through it.",
      inputSchema: {
        gameId: z.number().int().describe('From league.history.'),
      },
      annotations: READ_ONLY,
    },
    async ({ gameId }) => {
      try {
        return reply(await (await assist()).match({ gameId }))
      } catch (err) {
        return failed(err)
      }
    },
  )

  return server
}
