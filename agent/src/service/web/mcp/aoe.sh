#!/usr/bin/env bash
# Writes aoe.json: what the app's Age of Empires MCP tools answer in a game
# and for a review (app/src/lib/aoe/brief.ts `brief` and `review`, over
# lib/aoe/analysis.ts `analyse`), computed by the real TypeScript in a
# throwaway node:24 with no network. frames/aoe/mcp.rs's test runs the
# controller's port over the same games and matches every text byte for byte.
#
# The names are lib/aoe/names.ts `parseNames` over made-up datasets with
# taught names laid over them as core/aoe/catalogue.ts `names()` does;
# `tables` is the same datasets as the feed reader hands them to the
# controller (edge/src/feed/catalogues.rs `aoe_names`, as
# ../fixtures/aoe.sh computes them).
#
# Every value is made up. Run after `app/node_modules` is installed (or name
# another with NODE_MODULES, mounted as an overlay); commit the result with
# any change to either implementation.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../../../.." && pwd)"
modules=()
if [ -n "${NODE_MODULES:-}" ]; then
  modules=(-v "$NODE_MODULES:/w/app/node_modules:O")
fi
podman run --rm --network none --log-driver=none -i -v "$repo:/w:ro" "${modules[@]}" -w /w/app \
  -e TZ=UTC docker.io/library/node:24 \
  bash -ec 'cat >/tmp/aoe.mts; node_modules/.bin/tsx /tmp/aoe.mts' >"$here/aoe.json" <<'TS'
const { analyse, NAME_KINDS } = await import('/w/app/src/lib/aoe/analysis.ts')
const { brief, review } = await import('/w/app/src/lib/aoe/brief.ts')
const { parseNames } = await import('/w/app/src/lib/aoe/names.ts')

// ── the datasets, the names and the reader's tables ──
const datasets = [
  {
    objects: {
      '83': 'Villager', '4': 'Archer', '13': 'Fishing Ship', '86': 'Stable', '87': 'Archery Range',
      '70': 'House', '109': { name: 'Town Center' }, '12': 'Barracks', '7': '7',
    },
    technologies: { '101': 'Feudal Age', '102': 'Castle Age', '103': 'Imperial Age', '22': 'Loom' },
    civilizations: { '1': 'Britons', '2': 'Franks', '3': 'Mayans' },
    maps: { '9': 'Arabia', '29': 'Arena' },
    terrain: {},
  },
  {
    data: {
      Unit: { '1790': { LanguageNameId: 5001, Cost: { Food: 60 }, TrainTime: 12 } },
      Building: {},
      Tech: {
        '101': { LanguageNameId: 1, ResearchTime: 130 },
        '102': { LanguageNameId: 2, Cost: { Food: 800, Gold: 200 }, ResearchTime: 157 },
        '103': { LanguageNameId: 3, ResearchTime: 0 },
      },
    },
  },
  { '14001': 'Shrivamsha Rider' },
]
const text = (v: any): string | undefined =>
  typeof v === 'string' ? v : v && typeof v === 'object' && typeof v.name === 'string' ? v.name : undefined
const named = (section: any) =>
  Object.fromEntries(Object.entries(section ?? {}).flatMap(([k, v]) => (text(v) === undefined ? [] : [[k, text(v)]])))
const group = (rows: any, tech: boolean) =>
  Object.fromEntries(
    Object.entries(rows ?? {}).map(([k, r]: [string, any]) => {
      const sid = r?.LanguageNameId
      const name = typeof sid === 'number' ? (text((datasets[2] as any)[String(sid + 9000)]) ?? null) : null
      const c = r?.Cost ?? {}
      const n = (v: unknown) => (typeof v === 'number' && Number.isFinite(v) ? v : 0)
      return [k, [name, n(c.Food), n(c.Wood), n(c.Gold), n(c.Stone), n(tech ? r?.ResearchTime : r?.TrainTime)]]
    }),
  )
const [ref, tree] = datasets as any[]
const tables = {
  whole: true,
  objects: named(ref.objects),
  techs: named(ref.technologies),
  civs: named(ref.civilizations),
  maps: named(ref.maps),
  terrain: {},
  unit: group(tree.data.Unit, false),
  building: group(tree.data.Building, false),
  tech: group(tree.data.Tech, true),
}
const taught: [string, string][] = [['unit 1791', 'Taught Unit'], ['civ 99', 'Taught Civ']]
const base = parseNames(datasets[0], datasets[1], datasets[2])
const mine = new Map(taught)
const names = {
  ...base,
  ...Object.fromEntries(NAME_KINDS.map((k) => [k, (id: number) => mine.get(`${k} ${String(id)}`) ?? base[k](id)])),
}

// ── the games ──
const player = (n: number, name: string, civ: number, team?: number) => ({
  player_number: n, name, civ_id: civ, color_id: n, player_type: 2, ...(team === undefined ? {} : { resolved_team_id: team }),
})
const lobby = (owner: number, mapId: unknown, players: unknown[]) => ({
  gameId: 'x', owner, startedAt: 1_765_000_000, version: '101.103', build: 166_000, players,
  settings: { resolved_map_id: mapId }, map: { width: 120, height: 120 },
})
const say = (t: number, text: string, p?: number) => ({ t, k: 'chat', text, ...(p === undefined ? {} : { p }) })
const state = (t: number, players: unknown[]) => ({ t, k: 'state', players })
const numbered = (ops: Record<string, unknown>[]) => ops.map((op, i) => ({ i, ...op }))

// A team game, live: the player and an ally against two.
const teamOps = numbered([
  { t: 1000, k: 'queue', p: 1, unit: 83, amount: 3 },
  state(60_000, [{ p: 1, resources: 300, objects: 10 }]),
  { t: 100_000, k: 'research', p: 4, tech: 101 },
  { t: 100_000, k: 'build', p: 3, building: 87, x: 5, y: 5 },
  { t: 200_000, k: 'research', p: 3, tech: 101 },
  say(230_000, '<player_id,4,0> advanced to the Feudal Age'),
  { t: 270_000, k: 'research', p: 1, tech: 101 },
  { t: 300_000, k: 'research', p: 4, tech: 102 },
  state(300_000, [{ p: 1, resources: 900, objects: 40 }, { p: 3, resources: 100, objects: 50 }]),
  say(330_000, '<player_id,3,0> advanced to the Feudal Age'),
  say(400_000, '<player_id,1,0> advanced to the Feudal Age'),
  say(460_000, '<player_id,4,0>  ha alcanzado la Edad de los Castillos'),
  say(500_000, '--Villager Created--'),
  { t: 600_000, k: 'queue', p: 3, unit: 4, amount: 12 },
  { t: 600_500, k: 'queue', p: 3, unit: 13 },
  state(600_000, [{ p: 1, resources: 2500.75, objects: 120 }, { p: 3, resources: 1500, objects: 90 }]),
  { t: 620_000, k: 'build', p: 3, building: 86, x: 1, y: 2 },
  { t: 621_000, k: 'build', p: 3, building: 70, x: 3, y: 2 },
  { t: 622_000, k: 'build', p: 3, building: 70, x: 4, y: 2 },
  say(640_000, '--House Built--'),
  say(641_000, '--House Built--'),
  say(645_000, '--Loom Research Complete--'),
  { t: 650_000, k: 'queue', p: 1, unit: 4, amount: 2 },
  { t: 650_000, k: 'research', p: 3, tech: 102 },
  { t: 655_000, k: 'queue', p: 4, unit: 1790, amount: 2 },
  { t: 656_000, k: 'queue', p: 4, unit: 1791 },
  { t: 657_000, k: 'queue', p: 4, unit: 7, amount: 4 },
  { t: 658_000, k: 'queue', p: 4 },
  say(660_000, '--Something else--'),
  say(661_000, '--Something else--'),
  say(680_000, '--Your units are being attacked by Player 3!--'),
  { t: 690_000, k: 'queue', p: 1, unit: 83 },
  { t: 690_000, k: 'research', p: 4, tech: 103 },
  say(690_500, '@#4<player_id,4,0>: gl <player_id,2,0>'),
  { t: 700_000, k: 'view', p: 1 },
])
const team = lobby(1, 9, [player(1, 'Me', 1, 2), player(2, 'Ally', 2, 2), player(3, 'Rival', 2, 3), player(4, 'Foe', 99, 3)])

// A 1v1 the opponent resigned, over: the review's minutes and a result.
const duelOps = numbered([
  { t: 2000, k: 'queue', p: 1, unit: 83, amount: 4 },
  { t: 3000, k: 'build', p: 1, building: 70, x: 1, y: 1 },
  { t: 3500, k: 'build', p: 1, building: 70, x: 2, y: 1 },
  { t: 4000, k: 'build', p: 1, building: 70, x: 3, y: 1 },
  { t: 5000, k: 'build', p: 2, building: 12, x: 9, y: 9 },
  { t: 90_000, k: 'research', p: 1, tech: 22 },
  { t: 250_000, k: 'research', p: 1, tech: 101 },
  state(299_000, [{ p: 1, resources: 200, objects: 30 }, { p: 2, resources: 150, objects: 28 }]),
  state(301_000, [{ p: 1, resources: 250, objects: 31 }]),
  say(380_000, '<player_id,1,0> advanced to the Feudal Age'),
  say(390_000, '--Villager Created--'),
  say(391_000, '--Villager Created--'),
  say(392_000, '--Archer Created--'),
  say(400_000, '--Barracks Built--'),
  say(410_000, '--Loom Research Complete--'),
  state(600_000, [{ p: 1, resources: 500, objects: 60 }, { p: 2, resources: 50, objects: 40 }]),
  { t: 700_000, k: 'queue', p: 1, unit: 4, amount: 5 },
  { t: 900_000, k: 'research', p: 1, tech: 102 },
  { t: 1_000_000, k: 'resign', p: 2 },
  { t: 1_000_500, k: 'end', leaderboards: [] },
])
const duel = lobby(1, 29, [player(1, 'Me', 3), player(2, 'Opp', 1)])

// Watched, not played (the owner is not a player), early: nobody is `me`.
const watchedOps = numbered([
  { t: 5000, k: 'queue', p: 1, unit: 83 },
  say(20_000, 'hello'),
  { t: 30_000, k: 'resign', p: 2 },
])
const watched = lobby(7, '9', [player(1, 'A', 1), player(2, 'B', 2)])

// The player resigned: a loss, and the review's map from a string id.
const lostOps = numbered([
  state(310_000, [{ p: 1, resources: 10, objects: 3 }]),
  { t: 320_000, k: 'resign', p: 1 },
])
const lost = lobby(1, '29', [player(1, 'Me', 1), player(2, 'Them', 2)])

const games: Record<string, { lobby: any; ops: any[] }> = {
  team: { lobby: team, ops: teamOps },
  duel: { lobby: duel, ops: duelOps },
  watched: { lobby: watched, ops: watchedOps },
  lost: { lobby: lost, ops: lostOps },
}
const briefs: [string, number | null, number, boolean][] = [
  ['team', null, 60, false],
  ['team', 600_000, 60, false],
  ['team', null, 1200, true],
  ['duel', null, 60, false],
  ['watched', null, 60, false],
  ['lost', 0, 10, false],
]
const cases: Record<string, unknown>[] = []
for (const [game, since, window, holding] of briefs) {
  const g = games[game]!
  const analysis = analyse(g.lobby, g.ops, names)
  const data = brief({ lobby: g.lobby, analysis, ops: g.ops, names, live: true, holding, since, window })
  cases.push({ kind: 'brief', game, since, window, holding, text: JSON.stringify(data) })
}
for (const game of Object.keys(games)) {
  const g = games[game]!
  cases.push({ kind: 'review', game, text: JSON.stringify(review(g.lobby, analyse(g.lobby, g.ops, names), names)) })
}
process.stdout.write(`${JSON.stringify({ tables, taught, games, cases }, null, 1)}\n`)
TS
echo "wrote $here/aoe.json"
