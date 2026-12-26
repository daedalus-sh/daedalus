use super::{read, write, Access::Owner, Action};

/// A home that a computer keeps without NixOS: its one page.
pub(super) const ACTIONS: &[Action] = &[
    read("home.own", Owner)
        .answers("OwnHome")
        .browser("home", "fetchOwnHomeFn"),
    write("home.add_app", Owner)
        .takes("{ id: string }")
        .answers("OwnHome")
        .browser("home", "addHomeAppFn"),
    write("home.set_models", Owner)
        .takes("{ on: boolean }")
        .answers("OwnHome")
        .browser("home", "setHomeModelsFn"),
];
