// site/network.json in the site draft (wave 6.6.5, on the 6.5 path). Pure.
//
// The draft is the site draft: beside the site document's fields it may hold
// one member, `networkFile`, with the two parts of network.json the Network
// screen edits, whole: `exits` and `overrides` (each run's or app's exit,
// each direct client's forward proxy, each web app's reach). Everything else
// in the file (`allocations`) comes from the committed one, so an old draft
// never pins an allocation the configuration moved. No member is no edit:
// the file is neither read for the Apply nor written.
//
// Mirrors agent/controller-core/src/apply/network.rs: the same desired body,
// the same words on the bar, the same bytes (the managed form: the header
// line, then `jq -S` of the body). Since 6.5.6 the controller alone renders
// it for an Apply; this copy reads the draft for the Network screen.

// JSON all the way down, so the screen can be handed it as it is.
type Json = string | number | boolean | null | Json[] | { [k: string]: Json }
export type JsonObj = { [k: string]: Json }
/** The draft's member: the two edited parts of the file, whole. */
export type NetworkEditable = { exits: JsonObj; overrides: JsonObj }
