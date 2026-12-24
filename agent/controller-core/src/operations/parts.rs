use super::{read, write, Access::Owner, Action};

// What a machine is built of (wave 7.9): the parts and pictures a person adds, over the
// catalog the app ships.
pub(super) const ACTIONS: &[Action] = &[
    // What the server is built of, of the kinds it cannot read itself. A computer's is in
    // its policy.
    write("parts.choose", Owner)
        .takes("{ kind: ChosenKind; id: string | null }")
        .answers("{ ok: boolean }")
        .browser("parts", "chooseServerPartFn"),
    read("parts.list", Owner)
        .answers("KeptParts")
        .browser("parts", "fetchPartsFn")
        .keep(),
    // An added part goes whole; one of the catalog is again as the app ships it.
    write("parts.remove", Owner)
        .takes("{ id: string }")
        .answers("{ ok: boolean }")
        .browser("parts", "removePartFn"),
    write("parts.remove_picture", Owner)
        .takes("{ id: string }")
        .answers("{ ok: boolean }")
        .browser("parts", "removePartPictureFn"),
    // No id adds one.
    write("parts.save", Owner)
        .takes("PartToSave")
        .answers("{ id: string }")
        .browser("parts", "savePartFn"),
    // PNG, JPEG or WebP, 1 MB and 2048 pixels a side at most: the page makes it so.
    write("parts.set_picture", Owner)
        .takes("{ id: string; base64: string }")
        .answers("KeptPicture")
        .browser("parts", "setPartPictureFn"),
];
