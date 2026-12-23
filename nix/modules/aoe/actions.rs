//! Its actions: compiled into controller-core by its line in
//! controller-core/src/operations.rs.
use super::{may, need, read, write, Access::Owner, Action, Arg};

const LIMIT: Arg = may(
    "limit",
    r#"{"description":"How many games. Default 10.","type":"integer","minimum":1,"maximum":50}"#,
);
const SINCE: Arg = may(
    "since",
    r#"{"description":"The `cursor` of the previous answer: `happened` then holds only what came after.","type":"number","minimum":0}"#,
);
const REGION: Arg = may(
    "region",
    r#"{"description":"A rectangle in fractions of the window: [left, top, right, bottom]. Overrides `view`.","minItems":4,"maxItems":4,"type":"array","items":{"type":"number","minimum":0,"maximum":1}}"#,
);

pub(super) const ACTIONS: &[Action] = &[
    read("aoe.history", Owner)
        .answers("AoeList")
        .browser("aoe", "fetchAoeGamesFn")
        .keep()
        .game(
            "/mcp/aoe",
            3,
            "Past games",
            "For between games. The kept games, newest first (map, length in minutes, result as far as the recording says, the player's civilization, opponents, age-up times), and the form over the last 20: record, mean age-up times, civilizations played. `key` opens one in aoe.match.",
            &[LIMIT],
        ),
    read("aoe.match", Owner)
        .takes("{ key: string }")
        .answers("AoeGame | null")
        .browser("aoe", "fetchAoeGameFn")
        .keep()
        .game(
            "/mcp/aoe",
            4,
            "One past game",
            "For a review. One game, every player: age-up times, build order (buildings and techs in the order clicked), units queued, buildings placed, market, actions a minute, and objects owned and resources held at 5, 10, 15… minutes; what the game told the player it made; and the game's events.",
            &[need("key", r#"{"type":"string","minLength":1,"maxLength":128,"description":"From aoe.history."}"#)],
        ),
    // Say what an unknown id is ("tech 906").
    write("aoe.name", Owner)
        .takes("{ kind: 'unit' | 'building' | 'tech' | 'civ' | 'map'; id: number; name: string }")
        .answers("{ ok: true }")
        .browser("aoe", "teachAoeNameFn")
        .game(
            "/mcp/aoe",
            5,
            "Name an unknown id",
            "Save what an id is, as the player said it: `unnamed` in aoe.now or aoe.match lists the ids no dataset names (\"tech 906\"). From then on that id comes named in every game, old ones included. An empty `name` forgets a saved one. Only what the player said, never a guess.",
            &[
                need("kind", r#"{"type":"string","enum":["unit","building","tech","civ","map"],"description":"The kind, as in the label: \"tech 906\" is a tech."}"#),
                need("id", r#"{"type":"integer","minimum":0,"maximum":1000000,"description":"The number, as in the label."}"#),
                need("name", r#"{"type":"string","maxLength":80,"description":"What it is, in the player's words. Empty forgets it."}"#),
            ],
        ),
    read("aoe.now", Owner)
        .answers("AoeLive")
        .browser("aoe", "fetchAoeLiveFn")
        .game(
            "/mcp/aoe",
            1,
            "Everything, right now",
            "The one call. In a game: clock, alerts worth saying now, the player, allies and enemies (civilization, age and age-up times, units queued lately and overall, buildings placed, techs, market, objects owned and resources held), what the game told the player it made, and what happened lately. Between games: the reader and the last games. Pass the last `cursor` as `since` for only what is new; add `picture` to see the game in the same answer.",
            &[
                SINCE,
                may("window", r#"{"description":"Without `since`: how many game seconds back `happened` looks. Default 60.","type":"integer","minimum":10,"maximum":1200}"#),
                may("picture", r#"{"description":"Also return the newest picture of the game: full, the minimap, or resources (the top-left bar: food, wood, gold, stone, population, idle villagers). Heavier.","type":"string","enum":["full","minimap","resources"]}"#),
            ],
        ),
    read("aoe.screen", Owner)
        .game(
            "/mcp/aoe",
            2,
            "The picture of the game",
            "The newest picture of the game window alone, with its age (taken every 5 seconds while the game is on screen). `view`: full (scaled down), minimap (the bottom-right corner of the default interface) or resources (the top-left resource bar: each stockpile, the population, idle villagers). `region` cuts any other rectangle.",
            &[
                may("view", r#"{"description":"Default full.","type":"string","enum":["full","minimap","resources"]}"#),
                REGION,
            ],
        ),
];
