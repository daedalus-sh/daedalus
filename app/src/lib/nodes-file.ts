import type { NodePolicy } from '../host/schema'
import {
  arrayOf,
  type Decoder,
  decode,
  int,
  nullable,
  obj,
  optional,
  recordOf,
  str,
} from './contract/decode'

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
// machine Settings › Features assigned it to (a node's id, "box" for this
// box's own provider, null once withdrawn or its machine left), the provider
// kind, the model and the stored revision the next reassignment names. The
// controller writes them (`placement.assign` → nodes.write_file with a bind);
// this renderer only carries what the committed file holds, exactly as
// controller-core `render::nodes::carry` does. A schema 1 file still reads,
// with no bindings; the controller's next write makes it schema 2.

export const NODES_SCHEMA_VERSION = 2

/** This box's own provider, as a binding's machine. */
export const BOX = 'box'

/** A DNS label: what a node is called on the network. */
export const NODE_NAME_RE = /^[a-z0-9]([a-z0-9-]{0,30}[a-z0-9])?$/

type NodesFileNode = {
  id: string
  name: string
  os: string
  /** Offered providers only, by kind, each with the port it answers on. */
  providers: Record<string, { port: number }>
}

/** One model alias's binding, fields in the order the file holds them. */
export type NodesBinding = {
  machine: string | null
  kind: string
  model: string
  revision: number
}

export type NodesBindings = Record<string, NodesBinding>

export type NodesFile = {
  schemaVersion: number
  nodes: NodesFileNode[]
  bindings: NodesBindings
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

/** The network name a row resolves to: the policy's label, else the hostname's slug. */
export function netNameOf(n: { hostname: string; policy: NodePolicy | null }): string {
  return n.policy?.name ?? slugOf(n.hostname)
}

/** What an approved node contributes; the caller has already resolved its policy. */
export type NodeForFile = {
  id: string
  name: string
  os: string
  providers: Record<string, { port: number; offer: boolean }>
}

/**
 * `bindings` as these machines can carry them: one whose machine is not
 * among them (it left) is unassigned, its revision moved on. Sorted by
 * alias, each binding's fields in file order.
 */
export function carryBindings(
  bindings: NodesBindings,
  nodes: readonly { id: string }[],
): NodesBindings {
  const ids = new Set(nodes.map((n) => n.id))
  return Object.fromEntries(
    Object.keys(bindings)
      .sort((a, b) => (a < b ? -1 : a > b ? 1 : 0))
      .map((alias) => {
        const b = bindings[alias] as NodesBinding
        const gone = b.machine !== null && b.machine !== BOX && !ids.has(b.machine)
        return [
          alias,
          {
            machine: gone ? null : b.machine,
            kind: b.kind,
            model: b.model,
            revision: gone ? b.revision + 1 : b.revision,
          },
        ]
      }),
  )
}

/**
 * The file for these machines, with `bindings` (the committed file's, read
 * by `bindingsOfNodesFile`) carried over them.
 */
export function renderNodesFile(
  nodes: readonly NodeForFile[],
  bindings: NodesBindings = {},
): string {
  const doc: NodesFile = {
    schemaVersion: NODES_SCHEMA_VERSION,
    nodes: [...nodes]
      .sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))
      .map((n) => ({
        id: n.id,
        name: n.name,
        os: n.os,
        providers: Object.fromEntries(
          Object.entries(n.providers)
            .filter(([, p]) => p.offer)
            .sort(([a], [b]) => (a < b ? -1 : 1))
            .map(([kind, p]) => [kind, { port: p.port }]),
        ),
      })),
    bindings: carryBindings(bindings, nodes),
  }
  return `${JSON.stringify(doc, null, 2)}\n`
}

/** The same machines as an engine before 6.6.6 wrote them (schema 1). */
export function renderNodesFileV1(nodes: readonly NodeForFile[]): string {
  const { nodes: rendered } = JSON.parse(renderNodesFile(nodes)) as NodesFile
  return `${JSON.stringify({ schemaVersion: 1, nodes: rendered }, null, 2)}\n`
}

const nodeDecoder = obj({
  id: str,
  name: str,
  os: str,
  providers: optional(recordOf(obj({ port: int })), {}),
})

const bindingDecoder: Decoder<NodesBinding> = obj({
  machine: nullable(str),
  kind: str,
  model: str,
  revision: int,
})

const nodesFileDecoder = obj({
  schemaVersion: int,
  nodes: arrayOf(nodeDecoder),
  bindings: optional(nullable(recordOf(bindingDecoder)), null),
})

/** The gateway's alias rule (controller-core `render::nodes::alias`). */
export const ALIAS_RE = /^[a-z0-9][a-z0-9._-]{0,62}$/

/**
 * A committed nodes.json, schema 1 or 2, or an Error naming what is wrong
 * with it. A schema 1 file reads with no bindings.
 */
export function parseNodesFile(raw: unknown): NodesFile {
  const { schemaVersion, nodes, bindings } = decode(nodesFileDecoder, raw)
  if (schemaVersion !== 1 && schemaVersion !== NODES_SCHEMA_VERSION) {
    throw new Error(`nodes.json: schemaVersion ${String(schemaVersion)} is not 1 or 2`)
  }
  if ((schemaVersion === 1) !== (bindings === null)) {
    throw new Error('nodes.json: schema 2 carries bindings, schema 1 none')
  }
  const parsed: NodesFile = { schemaVersion, nodes, bindings: bindings ?? {} }
  const ids = new Set(nodes.map((n) => n.id))
  for (const [alias, b] of Object.entries(parsed.bindings)) {
    if (
      !ALIAS_RE.test(alias) ||
      b.revision < 1 ||
      (b.machine !== null && b.machine !== BOX && !ids.has(b.machine))
    ) {
      throw new Error(`nodes.json: the binding of "${alias}" is not one`)
    }
  }
  const seen = new Set<string>()
  for (const n of parsed.nodes) {
    if (!NODE_NAME_RE.test(n.name)) throw new Error(`nodes.json: "${n.name}" is not a DNS label`)
    if (seen.has(n.name)) throw new Error(`nodes.json: two nodes are called "${n.name}"`)
    seen.add(n.name)
  }
  return parsed
}

/** The bindings of a committed file's text; none when there is none or it does not read. */
export function bindingsOfNodesFile(text: string | null): NodesBindings {
  if (text === null) return {}
  try {
    return parseNodesFile(JSON.parse(text)).bindings
  } catch {
    return {}
  }
}
