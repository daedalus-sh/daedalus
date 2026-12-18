import { McpServer } from '@modelcontextprotocol/sdk/server/mcp.js'
import { z } from 'zod'
import { VIEWS } from '../../core/aoe/assist'
import { NAME_KINDS } from '../../lib/aoe/analysis'
import { scopeRefusal } from '../../lib/mcp'
import type { McpIdentity } from './tokens'

// The Age of Empires II tools, as their own MCP server at /mcp/aoe: like
// League's (host/mcp/league.ts), a game assistant is granted this one and
// holds nothing that can change the box. Every tool reads but aoe.name, which
// writes one row of the game's own names (aoe_names) and nothing else. ONE tool carries
// a game (aoe.now, the picture included when asked); the others are for
// between games. What they answer with is summed up on the box
// (lib/aoe/brief.ts), never the recording's raw operations.

const INSTRUCTIONS = `Age of Empires II: Definitive Edition, read from the recording the game writes on the player's own Mac or PC while they play. Read-only, but for aoe.name, which saves what an unknown id is.

aoe.now is the one call. In a game it answers with the clock, \`alerts\` (the few things worth saying now: an idle Town Center, resources banked, an attack, an enemy's age-up and when it lands, a first Stable or Castle placed, an army being built faster than yours), the player (\`me\`), allies and enemies: civilization, age, age-up times, what they queued lately and overall, buildings placed, techs, market, and the game's own two figures (objects owned and resources held). \`happened\` says what is new. Do not chain calls: one aoe.now per turn.

Call it again as the game goes, passing the \`cursor\` it returned as \`since\`. The game is slow; every minute or two is plenty.

Read the figures for what they are: "queued" and "placed" are clicks (a unit queued may have been cancelled, a building placed may not stand); \`made\` (villagers and units created, buildings finished, research done) is what the game told the player, so it is real, and it exists for the player alone. \`objects\` (units plus buildings owned) is the closest thing to a score; a large \`resources\` is unspent, not a lead. \`resources\` is one sum: the recording never splits it into food, wood, gold and stone; the resource bar on screen does (\`picture: resources\`). A recording is a few seconds behind the game.

Advice: lead with the alert or the decision, in a sentence or two. Counter what the enemy is queuing lately (their units by name are in \`queuedLately\`), with the player's civilization and age in mind. Offer, don't order: the player sees the screen and you do not, unless you ask for \`picture\` (full, minimap, or resources: the top-left bar with each stockpile, the population and idle villagers), which is heavier and up to 5 seconds old.

In a ranked game the enemies' commands arrive only when it ends (\`held\` says so); then only their two figures are known.

Between games: aoe.history (results, civilizations, mean age-up times) and aoe.match (one game's build orders, economy by minute and events) for a review.

Names: the game's ids are named from community datasets, which lag the game. An id they do not know shows as its kind and number ("tech 906", "unit 1790"), and every answer that holds one lists it in \`unnamed\`. When one matters (the player just finished it, or an enemy is making it), say it plainly ("you just finished tech 906, what is it?") and, once the player says, save it with aoe.name: from then on it comes named, in this game and every other. Never guess a name to save: only what the player said.`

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

const assist = () => import('../../core/aoe/assist')

export function buildAoeServer(identity: McpIdentity): McpServer {
  const server = new McpServer({ name: 'aoe', version: '1' }, { instructions: INSTRUCTIONS })

  server.registerTool(
    'aoe.now',
    {
      title: 'Everything, right now',
      description:
        'The one call. In a game: clock, alerts worth saying now, the player, allies and enemies (civilization, age and age-up times, units queued lately and overall, buildings placed, techs, market, objects owned and resources held), what the game told the player it made, and what happened lately. Between games: the reader and the last games. Pass the last `cursor` as `since` for only what is new; add `picture` to see the game in the same answer.',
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
          .min(10)
          .max(1200)
          .optional()
          .describe('Without `since`: how many game seconds back `happened` looks. Default 60.'),
        picture: z
          .enum(VIEWS)
          .optional()
          .describe(
            'Also return the newest picture of the game: full, the minimap, or resources (the top-left bar: food, wood, gold, stone, population, idle villagers). Heavier.',
          ),
      },
      annotations: READ_ONLY,
    },
    async ({ since, window, picture }): Promise<ToolResult> => {
      try {
        const r = await (await assist()).now({
          since: since ?? null,
          window: window ?? null,
          picture: picture ?? null,
        })
        return reply(r.data, r.picture)
      } catch (err) {
        return failed(err)
      }
    },
  )

  server.registerTool(
    'aoe.screen',
    {
      title: 'The picture of the game',
      description:
        'The newest picture of the game window alone, with its age (taken every 5 seconds while the game is on screen). `view`: full (scaled down), minimap (the bottom-right corner of the default interface) or resources (the top-left resource bar: each stockpile, the population, idle villagers). `region` cuts any other rectangle.',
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
                'No picture is kept. The agent takes one every 5 seconds while the game is on screen (on a Mac, once Screen Recording is allowed for it).',
            })
          : reply({}, shot)
      } catch (err) {
        return failed(err)
      }
    },
  )

  server.registerTool(
    'aoe.history',
    {
      title: 'Past games',
      description:
        "For between games. The kept games, newest first (map, length in minutes, result as far as the recording says, the player's civilization, opponents, age-up times), and the form over the last 20: record, mean age-up times, civilizations played. `key` opens one in aoe.match.",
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
    'aoe.match',
    {
      title: 'One past game',
      description:
        "For a review. One game, every player: age-up times, build order (buildings and techs in the order clicked), units queued, buildings placed, market, actions a minute, and objects owned and resources held at 5, 10, 15… minutes; what the game told the player it made; and the game's events.",
      inputSchema: {
        key: z.string().min(1).max(128).describe('From aoe.history.'),
      },
      annotations: READ_ONLY,
    },
    async ({ key }) => {
      try {
        return reply(await (await assist()).match({ key }))
      } catch (err) {
        return failed(err)
      }
    },
  )

  server.registerTool(
    'aoe.name',
    {
      title: 'Name an unknown id',
      description:
        'Save what an id is, as the player said it: `unnamed` in aoe.now or aoe.match lists the ids no dataset names ("tech 906"). From then on that id comes named in every game, old ones included. An empty `name` forgets a saved one. Only what the player said, never a guess.',
      inputSchema: {
        kind: z.enum(NAME_KINDS).describe('The kind, as in the label: "tech 906" is a tech.'),
        id: z.number().int().min(0).max(1_000_000).describe('The number, as in the label.'),
        name: z.string().max(80).describe("What it is, in the player's words. Empty forgets it."),
      },
      annotations: {
        readOnlyHint: false,
        destructiveHint: false,
        idempotentHint: true,
        openWorldHint: false,
      },
    },
    async ({ kind, id, name }) => {
      // The one write on this endpoint: a read token is refused before any
      // work, in the words every write tool uses (6.9.2).
      if (identity.scope !== 'write') {
        return { content: [{ type: 'text', text: scopeRefusal('aoe.name') }], isError: true }
      }
      try {
        await (await import('../../core/aoe/catalogue')).teach(kind, id, name)
        const label = `${kind} ${String(id)}`
        return reply(name.trim() === '' ? { forgot: label } : { saved: { [label]: name.trim() } })
      } catch (err) {
        return failed(err)
      }
    },
  )

  return server
}
