use super::{asks, read, write, Access::Owner, Action};

// An app of the catalog on another computer (card 11.6): where it is, and what a person
// decides of it.
pub(super) const ACTIONS: &[Action] = &[
    // Every app a person put on another computer.
    read("apps.placed", Owner)
        .answers("PlacedApp[]")
        .browser("placing", "fetchPlacedAppsFn")
        .keep(),
    // One app: where it is, which computers can have it, and why the others cannot.
    read("apps.places", Owner)
        .takes("{ app: string }")
        .answers("AppPlaces | null")
        .browser("placing", "fetchAppPlacesFn"),
    // Run it there from now on; on the computer that has it, with what the catalog has
    // now. A value is what a person entered, by the secret's name.
    asks("apps.put", Owner)
        .takes("{ app: string; computer: string; values: Record<string, string> }")
        .answers("Placing")
        .browser("placing", "putAppFn"),
    // Its data stays there, unless `delete`: then it is gone.
    asks("apps.take_off", Owner)
        .takes("{ app: string; delete: boolean }")
        .answers("Placing")
        .browser("placing", "takeAppOffFn"),
    // Its computer left the home: it may be put on another one, where it starts empty.
    write("apps.forget_place", Owner)
        .takes("{ app: string }")
        .answers("Placing")
        .browser("placing", "forgetAppPlaceFn"),
];
