use super::{write, Access::Owner, Action};

pub(super) const ACTIONS: &[Action] = &[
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
