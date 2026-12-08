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
// What a tool answers with is computed here on the box (core/league/assist.ts
// and lib/league/): a reader in a game has seconds, so it gets sums, words and
// a short list of what changed, never the client's raw frames. Compact JSON,
// since indentation is tokens a reader pays for on every call.
//
// The tools tell what the player's own client and screen show. They do not
// track what the game hides from the player (enemy cooldowns, enemy gold),
// which Riot's rules for third-party tools forbid.

const INSTRUCTIONS = `League of Legends, read from the player's own client on their PC: the game being played, the shop, champion select, and the games already played. Read-only.

Start with league.status: it says whether the player is in a game, in champion select or neither, and which tool fits.

During a game, league.live is the one to call, and to call again: pass the \`cursor\` it returned as \`since\` and \`happened\` holds only what is new (kills, objectives, purchases, level 6/11/16). Its \`alerts\` are the few things worth saying out loud right now. Keep answers to the player short: they are playing.

league.shop does the sums before a purchase: gold, what the parts in the bag build into and what is left to pay, a quote for any item named in \`ask\`, and what the enemy team builds. It computes; the player decides. Offer a suggestion as a suggestion and let them confirm or correct it.

league.screen returns the newest picture of the game (taken every 5 seconds). It is slower and heavier than the other tools: use it now and then, for what the numbers cannot say. view=minimap shows where champions are; view=hud shows the player's own ability bar and cooldowns; view=full is the whole screen scaled down.

What these tools never tell: enemy cooldowns and enemy gold. The game hides them from the player and Riot forbids tracking them. Objective timers are computed from the season's rules and the game's own events; the in-game scoreboard is the authority. Item, spell and champion names come from the client and are in its language.`

type Content = { type: 'text'; text: string } | { type: 'image'; data: string; mimeType: string }
type ToolResult = { content: Content[]; isError?: boolean }

const READ_ONLY = { readOnlyHint: true, openWorldHint: false } as const

/** Run a tool, answering compact JSON; a failure is one sentence, never a stack. */
async function answer(run: () => Promise<unknown>): Promise<ToolResult> {
  try {
    return { content: [{ type: 'text', text: JSON.stringify(await run()) }] }
  } catch (err) {
    return {
      content: [{ type: 'text', text: err instanceof Error ? err.message : String(err) }],
      isError: true,
    }
  }
}

const assist = () => import('../../core/league/assist')

export function buildLeagueServer(): McpServer {
  const server = new McpServer({ name: 'league', version: '1' }, { instructions: INSTRUCTIONS })

  server.registerTool(
    'league.status',
    {
      title: 'Where things stand',
      description:
        'Whether the player is in a game, in champion select, in queue or out of the client, with their account, ranks and recent form. Call it first: `next` names the tool that fits.',
      inputSchema: {},
      annotations: READ_ONLY,
    },
    () => answer(async () => (await assist()).status()),
  )

  server.registerTool(
    'league.live',
    {
      title: 'The game being played',
      description:
        'The live game in one small answer: clock, alerts worth saying now, the player (level, gold, CS a minute, health, abilities), their lane opponent, the score and item-value lead, the main threat, both teams (level, KDA, items, summoner spells, respawn), objective timers and buffs, and what happened lately in words. Pass the last `cursor` as `since` to get only what is new.',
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
      },
      annotations: READ_ONLY,
    },
    ({ since, window }) =>
      answer(async () => (await assist()).live({ since: since ?? null, window: window ?? null })),
  )

  server.registerTool(
    'league.shop',
    {
      title: 'The sums before a purchase',
      description:
        "The player's gold and bag, the finished items their parts build into with what is left to pay and whether they can afford it now, a quote for each item named in `ask`, and what to build against: the enemy team's damage split by their items, each enemy's armor, magic resist and health bought, and the player's own defences. Sums only; the choice is the player's.",
      inputSchema: {
        ask: z
          .array(z.string().min(2).max(60))
          .max(6)
          .optional()
          .describe(
            'Item names to quote, in English or in the client\'s language ("Zhonya", "Reloj de Arena").',
          ),
      },
      annotations: READ_ONLY,
    },
    ({ ask }) => answer(async () => (await assist()).shop({ ask: ask ?? [] })),
  )

  server.registerTool(
    'league.screen',
    {
      title: 'The picture of the game',
      description:
        "The newest picture of the game window, taken every 5 seconds, with its age. Slower and heavier than the other tools: use it now and then. `view`: full (the whole screen, scaled down), minimap (where champions and wards are, at the screen's own resolution), hud (the player's ability bar, cooldowns, items and health), scores (the score strip). `region` cuts any other rectangle.",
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
        if (shot === null) {
          return {
            content: [
              {
                type: 'text',
                text: 'No picture is kept. The agent takes one every 5 seconds while a game is on screen.',
              },
            ],
          }
        }
        const { picture, ...about } = shot
        return {
          content: [
            {
              type: 'text',
              text: JSON.stringify({
                ...about,
                sent: `${String(picture.width)}x${String(picture.height)}`,
              }),
            },
            { type: 'image', data: picture.data, mimeType: 'image/jpeg' },
          ],
        }
      } catch (err) {
        return {
          content: [{ type: 'text', text: err instanceof Error ? err.message : String(err) }],
          isError: true,
        }
      }
    },
  )

  server.registerTool(
    'league.draft',
    {
      title: 'Champion select',
      description:
        "Champion select as it stands: the phase and seconds left, whether it is the player's turn to ban or pick, both teams' picks and hovers with each champion's type, the bans, and the player's own champions by mastery with their record in the kept games.",
      inputSchema: {},
      annotations: READ_ONLY,
    },
    () => answer(async () => (await assist()).draft()),
  )

  server.registerTool(
    'league.history',
    {
      title: 'Past games',
      description:
        'The kept games, newest first (champion, result, KDA, CS, minutes), and the form over the last 20: record, KDA, CS a minute, most-played champions. `gameId` opens one in league.match.',
      inputSchema: {
        limit: z.number().int().min(1).max(50).optional().describe('How many games. Default 10.'),
      },
      annotations: READ_ONLY,
    },
    ({ limit }) => answer(async () => (await assist()).history({ limit: limit ?? 10 })),
  )

  server.registerTool(
    'league.match',
    {
      title: 'One past game',
      description:
        "One finished game: both teams' final scoreboard (KDA, CS, gold, damage, vision), towers, dragons and barons, and for the last few games how the item-value lead and the kills moved through it.",
      inputSchema: {
        gameId: z.number().int().describe('From league.history.'),
      },
      annotations: READ_ONLY,
    },
    ({ gameId }) => answer(async () => (await assist()).match({ gameId })),
  )

  return server
}
