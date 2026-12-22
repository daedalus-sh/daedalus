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
    read("league.history", Owner)
        .answers("GameList")
        .browser("league", "fetchLeagueGamesFn")
        .game(
            "/mcp/league",
            3,
            "Past games",
            "For between games. The kept games, newest first (champion, result, KDA, CS, minutes), and the form over the last 20: record, KDA, CS a minute, most-played champions. `gameId` opens one in league.match.",
            &[LIMIT],
        ),
    read("league.league_key", Owner)
        .takes("{ node: string; kind: 'client' | 'lcu' | 'live'; key: string }")
        .answers("LeagueBody | null")
        .browser("league", "fetchLeagueKeyFn"),
    read("league.match", Owner)
        .takes("{ gameId: number }")
        .answers("GameDetail | null")
        .browser("league", "fetchLeagueGameFn")
        .game(
            "/mcp/league",
            4,
            "One past game",
            "For between games. One finished game: both teams' final scoreboard (KDA, CS, gold, damage, vision), towers, dragons and barons, and for the last few games how the item-value lead and the kills moved through it.",
            &[need("gameId", r#"{"type":"integer","minimum":-9007199254740991,"maximum":9007199254740991,"description":"From league.history."}"#)],
        ),
    read("league.now", Owner)
        .answers("LeagueLive")
        .browser("league", "fetchLeagueLiveFn")
        .game(
            "/mcp/league",
            1,
            "Everything, right now",
            "The one call. In a game: clock, alerts worth saying now, the player (level, gold, CS a minute, health, abilities), their lane opponent, the score and item-value lead, the main threat, both teams (level, KDA, items, summoner spells, respawn), objective timers and buffs, the shop's sums (what the bag builds into and what is left to pay, what the enemy builds, the player's defences) and what happened lately in words. In champion select: the draft, whose turn it is and the player's own champions. Otherwise: the account, ranks and recent form. Pass the last `cursor` as `since` for only what is new; add `picture` to see the game in the same answer.",
            &[
                SINCE,
                may("window", r#"{"description":"Without `since`: how many seconds back `happened` looks. Default 30.","type":"integer","minimum":5,"maximum":600}"#),
                may("picture", r#"{"description":"Also return the newest picture of the game: minimap, hud (ability bar and cooldowns), scores, or full. Heavier; leave out unless looking is the point.","type":"string","enum":["full","minimap","hud","scores"]}"#),
                may("ask", r#"{"description":"Item names to price for the player, in English or the client's language (\"Zhonya\").","maxItems":6,"type":"array","items":{"type":"string","minLength":2,"maxLength":60}}"#),
            ],
        ),
    // A machine's newest picture of the game, as a data URL — or null when it is still the
    // one taken at `since`.
    read("league.screen", Owner)
        .takes("{ node: string; since: string | null; game: string }")
        .answers("{ at: string; width: number; height: number; src: string } | null")
        .browser("league", "fetchLeagueScreenFn")
        .game(
            "/mcp/league",
            2,
            "The picture of the game",
            "The newest picture of the game window alone, with its age: for a second view after league.now, or any rectangle of the screen. `view`: full (scaled down), minimap and hud (at the screen's own resolution), scores. `region` cuts any other rectangle.",
            &[
                may("view", r#"{"description":"Default full.","type":"string","enum":["full","minimap","hud","scores"]}"#),
                REGION,
            ],
        ),
    write("players.add_player", Owner)
        .takes("{ name: string; id: string; op?: boolean }")
        .answers("PlayerOutcome")
        .browser("players", "addPlayerFn"),
    write("players.remove_player", Owner)
        .takes("{ uuid: string; id: string }")
        .answers("PlayerOutcome")
        .browser("players", "removePlayerFn"),
    write("players.set_player_op", Owner)
        .takes("{ uuid: string; op: boolean; id: string }")
        .answers("PlayerOutcome")
        .browser("players", "setPlayerOpFn"),
];
