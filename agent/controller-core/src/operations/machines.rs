use super::{asks, read, write, Access::Owner, Action};

pub(super) const ACTIONS: &[Action] = &[
    // Ask the box to restart: the root helper's `reboot`.
    asks("host.request_reboot", Owner)
        .answers("RebootAnswer")
        .browser("host", "requestRebootFn"),
    // One instruction to one machine: look for an update, or restart Claude.
    write("machine.command", Owner)
        .takes("{ id: string; command: Command }")
        .answers("CommandOk")
        .browser("nodes", "sendNodeCommandFn"),
    // Devices › Add and manage' cards: every decided machine with its policy, and the keys
    // waiting.
    read("machine.list", Owner)
        .answers("MachinesData")
        .browser("nodes", "fetchMachinesFn")
        .keep(),
    // A change to a policy, recorded under who made it (the card's "Last changed by").
    write("machine.policy", Owner)
        .takes("{ id: string; set: NodePolicy; unset: (keyof NodePolicy)[] }")
        .answers("{ ok: boolean }")
        .browser("nodes", "saveNodePolicyFn"),
    read("machine.report", Owner)
        .takes("{ id: string; board?: boolean; browsers?: boolean; macos?: boolean; ios?: boolean }")
        .answers("NodeSystemData | null")
        .browser("machines", "fetchNodeSystemFn")
        .keep_only(&["browsers"], &["false"]),
    // A phone's watch as the System page draws it.
    read("machines.accessory_system", Owner)
        .takes("{ id: string; releases?: boolean }")
        .answers("AccessorySystemData | null")
        .browser("machines", "fetchAccessorySystemFn")
        .keep(),
    // The strip above the box's own System tabs: its release, kernel and board.
    read("machines.box_head", Owner)
        .answers("BoxHead")
        .browser("machines", "fetchBoxHeadFn")
        .keep(),
    // What a computer has set up, ours or not: its owner allows it there; null is the server.
    // Private, so no app keeps it.
    read("machines.inventory", Owner)
        .takes("{ id: string | null }")
        .answers("Look")
        .browser("machines", "fetchInventoryFn"),
    // Every approved node: what the pickers on System and Claude offer beside this box.
    read("machines.machine_nodes", Owner)
        .answers("NodeRow[]")
        .browser("machines", "fetchMachineNodesFn")
        .keep(),
    // This box's own provider policy (subgen): offered or not, and its alias.
    read("nodes.box_providers", Owner)
        .answers("{ present: boolean; policy: BoxProviderPolicy }")
        .browser("nodes", "fetchBoxProvidersFn")
        .keep(),
    asks("nodes.forget_node", Owner)
        .takes("{ id: string }")
        .answers("{ ok: boolean }")
        .browser("nodes", "forgetNodeFn"),
    // The last gateway sync's summary, for the line under the models table.
    read("nodes.gateway_sync", Owner)
        .answers("SyncSummary | null")
        .browser("nodes", "fetchGatewaySyncFn"),
    // Turn santree on for a machine: a shell on the box as its operator, who has root
    // through sudo, once an admin confirmed it on a page that showed the machine and its
    // key.
    write("nodes.grant_santree", Owner)
        .takes("{ id: string; fingerprint: string }")
        .answers("SantreeGrant")
        .browser("nodes", "grantSantreeFn"),
    // What an Apply would do about the machines: the fields the bar shows ("gaming-pc
    // offers lemonade"), or none when site/nodes.json already holds what the table would
    // render.
    read("nodes.nodes_change", Owner)
        .answers("string[]")
        .browser("nodes", "fetchNodesChangeFn"),
    // What a node's provider serves, with each model as the operator's policy leaves it.
    read("nodes.provider_models", Owner)
        .takes("{ id: string; kind: ProviderKind }")
        .answers("{ reachable: boolean; error: string | null; version: string | null; models: (ProviderModel & ResolvedModel & { loaded: boolean; defaultAlias: string })[] }")
        .browser("nodes", "fetchProviderModelsFn"),
    // Restart the session host: every live terminal ends.
    write("nodes.restart_session_host", Owner)
        .answers("RootAnswer")
        .browser("nodes", "restartSessionHostFn"),
    asks("nodes.revoke_node", Owner)
        .takes("{ id: string }")
        .answers("{ ok: boolean }")
        .browser("nodes", "revokeNodeFn"),
    // Rotate the controller's key: both served for the grace, the old one retired after
    // it.
    asks("nodes.rotate_controller_key", Owner)
        .takes("{ grace: '1d' | '7d' | '30d' }")
        .answers("{ fingerprint: string; retiresAt: string | null }")
        .browser("nodes", "rotateControllerKeyFn"),
    // "Sync now": one reconcile, awaited, its summary returned.
    write("nodes.run_gateway_sync", Owner)
        .answers("SyncSummary")
        .browser("nodes", "runGatewaySyncFn"),
    // Name a phone's watch: the one thing about it the box holds.
    write("nodes.save_accessory_name", Owner)
        .takes("{ id: string; name: string }")
        .answers("Result<true>")
        .browser("nodes", "saveAccessoryNameFn"),
    write("nodes.save_box_providers", Owner)
        .takes("{ subgen: { offer: boolean; alias: string } }")
        .answers("{ ok: boolean }")
        .browser("nodes", "saveBoxProvidersFn"),
    // The session host's line, afresh: what the restart's confirm counts.
    read("nodes.session_host", Owner)
        .answers("SessionHostLine | null")
        .browser("nodes", "fetchSessionHostFn")
        .keep(),
];
