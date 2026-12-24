use super::{asks, read, write, Access::Owner, Action};

// The models from outside the house (wave 7.10). A key goes in and never
// comes out: no answer here carries one.
pub(super) const ACTIONS: &[Action] = &[
    // Ask a service what it has, with the key just pasted; nothing is kept.
    write("sources.check", Owner)
        .takes("{ kind: SourceKind; base: string | null; key: string }")
        .answers("Result<SourceFound>")
        .browser("sources", "checkSourceFn"),
    write("sources.add", Owner)
        .takes("{ kind: SourceKind; name: string; base: string | null; key: string; every: boolean; chosen: string[] }")
        .answers("Result<{ id: string }>")
        .browser("sources", "addSourceFn"),
    write("sources.change", Owner)
        .takes("{ id: string; name: string; every: boolean; chosen: string[] }")
        .answers("Result<null>")
        .browser("sources", "changeSourceFn"),
    asks("sources.key", Owner)
        .takes("{ id: string; key: string }")
        .answers("Result<null>")
        .browser("sources", "replaceSourceKeyFn"),
    read("sources.list", Owner)
        .answers("Source[] | null")
        .browser("sources", "fetchSources")
        .keep(),
    // What it has now, where its list is open; else what it had when its key was given.
    read("sources.models", Owner)
        .takes("{ id: string }")
        .answers("SourceModel[]")
        .browser("sources", "fetchSourceModels"),
    // Its models, its key in LiteLLM and its record, in that order.
    asks("sources.remove", Owner)
        .takes("{ id: string }")
        .answers("Result<null>")
        .browser("sources", "removeSourceFn"),
    write("sources.switch", Owner)
        .takes("{ id: string; on: boolean }")
        .answers("Result<null>")
        .browser("sources", "switchSourceFn"),
    // One short question to one of its models, through LiteLLM.
    write("sources.try", Owner)
        .takes("{ id: string }")
        .answers("Result<{ model: string }>")
        .browser("sources", "trySourceFn"),
];
