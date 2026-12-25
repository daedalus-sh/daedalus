// `site/nodes.json`: the machines that joined this box, as nix needs them.
//
// A node is a Postgres row — its key, its state, its policy, what it last
// said about itself — and most of that nothing nix builds from. What nix
// DOES build from is here, and only that: which machines exist, what each is
// called on the network, what OS it runs, and which providers it offers on
// which ports. gatus probes a provider's health from it, the log bridge
// scrapes a lemonade node from it, and LiteLLM's base URL is a node's name.
// No MAC and no address: the household's device inventory is kept out of
// every git history on purpose, and the address is the lease's — pi-hole
// gives the lease the name (the controller writes the line that does),
// so `<name>.<lan domain>` follows the machine wherever the pool puts it.
//
// Rendered by an Apply like apps.json (the controller's `apply.run`), or, with the
// controller as its writer, by the controller from the same rows on every
// change (host/nodes-file-sync.ts, agent controller-core nodes_file, which
// must resolve exactly as nodesForFile does: its parity fixture runs this
// code). Read back by
// platform/site.nix as `fleet.nodes`; example-host/site/nodes.json is its sample.
//
// Schema 2 (Daedalus 1.0 wave 6.6.6) adds `bindings`: by model alias, the
// machine Devices › What each does assigned it to (a node's id, "box" for this
// box's own provider, null once withdrawn or its machine left), the provider
// kind, the model and the stored revision the next reassignment names. The
// controller writes them (`placement.assign` → nodes.write_file with a bind);
// this renderer only carries what the committed file holds, exactly as
// controller-core `render::nodes::carry` does. A schema 1 file still reads,
// with no bindings; the controller's next write makes it schema 2.

/** A DNS label: what a node is called on the network. */
export const NODE_NAME_RE = /^[a-z0-9]([a-z0-9-]{0,30}[a-z0-9])?$/

/** One model alias's binding, fields in the order the file holds them. */
export type NodesBinding = {
  machine: string | null
  kind: string
  model: string
  revision: number
  /** The other computers that may answer, in order. */
  also?: { machine: string; kind: string; model: string }[]
  /** Wake one of them when none is awake. */
  wake?: boolean
  /** The outside model that answers, and costs, when none of them can. */
  outside?: string
}

/**
 * A DNS label from a hostname: lowercase, anything else a hyphen, runs
 * collapsed, ends trimmed, at most 32 characters. "Santiago's MacBook Pro
 * (2)" → "santiagos-macbook-pro-2". Empty input names nothing.
 */
export function slugOf(hostname: string): string {
  return hostname
    .toLowerCase()
    .replace(/['’]/g, '')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 32)
    .replace(/-+$/g, '')
}
