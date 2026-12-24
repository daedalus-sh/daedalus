import { useEffect, useRef, useState } from 'react'

import type { NodePolicy } from '../../host/node-policy'
import { POLICY_DEFAULTS } from '../../lib/agent/policy'
import { NODE_NAME_RE } from '../../lib/nodes-file'
import { DEFAULT_PORT, NODE_PROVIDER_KINDS, type ProviderKind } from '../../lib/providers/kinds'
import type { ModelPolicy } from '../../lib/providers/policy'
import type { NodeRow } from '../../lib/repo/nodes'
import { parallelOf } from '../../lib/runners'
import { useShown } from '../../lib/shown'
import { saveNodePolicyFn } from '../../server/nodes'
import { useAction } from '../use-action'

// The state behind an approved computer's settings: the typed fields, the
// switches shown optimistically, and one save per edit. A save is a change
// by key (lib/repo/nodes.ts `PolicyPatch`): the key the edit is about, and
// nothing else, so a change the computer asked for from its menu bar while
// this page was open is never undone by an edit of another key here. The
// two keys whose value is a whole object — providers — is built
// on the policy the page last saved, so two quick edits of the same object
// chain. santree ON is not a save: the switch opens the confirmation
// (./santree-grant.tsx), as the Mac's menu does. The page
// (./settings.tsx) only draws what this holds.

export type PolicyEditor = ReturnType<typeof usePolicyEditor>

/** A change by key: the keys to set, the keys to clear. */
type Patch = { set: NodePolicy; unset: (keyof NodePolicy)[] }

/** `p` with `patch` applied, as the row will hold it. */
function applied(p: NodePolicy, patch: Patch): NodePolicy {
  const next: NodePolicy = { ...p, ...patch.set }
  for (const k of patch.unset) delete next[k]
  return next
}

/** One key set, or cleared when `value` is undefined. */
/**
 * The providers a save sends back: the kinds the engine knows. A kind the engine
 * dropped stays in a stored policy, and the server refuses a save that carries it, so
 * the first save from the page clears it.
 */
function knownKinds(p: NodePolicy['providers']): NodePolicy['providers'] {
  return Object.fromEntries(
    Object.entries(p ?? {}).filter(([k]) => (NODE_PROVIDER_KINDS as readonly string[]).includes(k)),
  )
}

function only<K extends keyof NodePolicy>(key: K, value: NodePolicy[K] | undefined): Patch {
  return value === undefined ? { set: {}, unset: [key] } : { set: { [key]: value }, unset: [] }
}

export function usePolicyEditor(n: NodeRow, opts: { askSantree?: boolean } = {}) {
  const { run, busy, error, what } = useAction()
  // The name is typed, so it is held here and saved on blur or Enter; the
  // switches save on click.
  const [name, setName] = useState(n.policy.displayName ?? '')
  const [netName, setNetName] = useState(n.policy.name ?? '')
  // A port field per kind: typed, so held here and saved on blur, the way
  // the names are. Adding a kind to NODE_PROVIDER_KINDS fills this in.
  const [ports, setPorts] = useState<Record<string, string>>(() =>
    Object.fromEntries(
      NODE_PROVIDER_KINDS.map((k) => [k, String(n.policy.providers?.[k]?.port ?? DEFAULT_PORT[k])]),
    ),
  )
  const [workdir, setWorkdir] = useState(n.policy.claudeWorkdir ?? '')

  // The policy as the page last saved it, until the reload brings the row
  // back: what the whole-object keys build on, and what the typed fields
  // compare against.
  const base = useRef<NodePolicy>(n.policy)
  useEffect(() => {
    base.current = n.policy
  }, [n.policy])
  // Not saved: what it was compared with is so again, and the same edit can be tried once more.
  useEffect(() => {
    if (error !== null) base.current = n.policy
  }, [error, n.policy])
  const save = (patch: Patch, of?: string) => {
    base.current = applied(base.current, patch)
    run(() => saveNodePolicyFn({ data: { id: n.id, set: patch.set, unset: patch.unset } }), {
      what: of ?? Object.keys(patch.set)[0] ?? patch.unset[0] ?? '',
    })
  }
  /** Why the last change of this one was not kept, to be said beside it. */
  const wrong = (of: keyof NodePolicy | (string & {})) =>
    error !== null && what === of ? error : undefined
  const saveName = () => {
    const trimmed = name.trim()
    if (trimmed === (base.current.displayName ?? '')) return
    save(only('displayName', trimmed === '' ? undefined : trimmed))
  }
  // The network name: a label, or empty for the hostname's slug. Checked
  // here so a bad one never leaves the field, and again on the server.
  const netNameBad = netName !== '' && !NODE_NAME_RE.test(netName)
  const saveNetName = () => {
    const trimmed = netName.trim().toLowerCase()
    setNetName(trimmed)
    if (trimmed === (base.current.name ?? '') || (trimmed !== '' && !NODE_NAME_RE.test(trimmed))) {
      return
    }
    save(only('name', trimmed === '' ? undefined : trimmed))
  }
  const providerOf = (kind: ProviderKind): { port: number; offer: boolean } => {
    const p = n.policy.providers?.[kind]
    return { port: p?.port ?? DEFAULT_PORT[kind], offer: p?.offer ?? false }
  }
  const saveProvider = (kind: ProviderKind, next: { port: number; offer: boolean }) => {
    const models = base.current.providers?.[kind]?.models
    save(
      only('providers', {
        ...knownKinds(base.current.providers),
        [kind]: models === undefined ? next : { ...next, models },
      }),
    )
  }
  // The per-model curation rides the same key: one model's change, merged
  // into the providers the page last saved.
  const changeModel = (kind: ProviderKind, id: string, patch: ModelPolicy) => {
    const stored = base.current.providers?.[kind]
    const current = { ...providerOf(kind), ...stored }
    const models = current.models ?? {}
    const next: ModelPolicy = { ...models[id], ...patch }
    for (const k of Object.keys(next) as (keyof ModelPolicy)[]) {
      if (next[k] === undefined) delete next[k]
    }
    const { [id]: _old, ...others } = models
    const merged = Object.keys(next).length === 0 ? others : { ...others, [id]: next }
    const { models: _m, ...rest } = current
    save(
      only('providers', {
        ...knownKinds(base.current.providers),
        [kind]: Object.keys(merged).length === 0 ? rest : { ...rest, models: merged },
      }),
      `model ${id}`,
    )
  }
  const setPort = (kind: ProviderKind, v: string) => {
    setPorts((was) => ({ ...was, [kind]: v }))
  }
  const portBad = (kind: ProviderKind) => {
    const p = Number(ports[kind])
    return !Number.isInteger(p) || p < 1 || p > 65535
  }
  const savePort = (kind: ProviderKind) => {
    if (portBad(kind)) return
    const current = providerOf(kind)
    const p = Number(ports[kind])
    if (p !== current.port) saveProvider(kind, { ...current, port: p })
  }
  const saveWorkdir = () => {
    const trimmed = workdir.trim()
    if (trimmed === (base.current.claudeWorkdir ?? '')) return
    save(only('claudeWorkdir', trimmed === '' ? undefined : trimmed))
  }

  // Shown as flipped the moment they are, while the save runs (lib/shown.ts).
  const failed = error !== null
  const [awake, showAwake] = useShown(n.policy.awakeHold ?? POLICY_DEFAULTS.awakeHold, busy, failed)
  const [claude, showClaude] = useShown(
    n.policy.claudeRemoteControl ?? POLICY_DEFAULTS.claudeRemoteControl,
    busy,
    failed,
  )
  const [santree, showSantree] = useShown(n.policy.santree ?? POLICY_DEFAULTS.santree, busy, failed)
  const setAwake = (v: boolean) => {
    showAwake(v)
    save(only('awakeHold', v))
  }
  const setClaude = (v: boolean) => {
    showClaude(v)
    save(only('claudeRemoteControl', v))
  }
  const [alertLink, showAlertLink] = useShown(
    n.policy.alertLinkDown ?? POLICY_DEFAULTS.alertLinkDown,
    busy,
    failed,
  )
  const setAlertLink = (v: boolean) => {
    showAlertLink(v)
    save(only('alertLinkDown', v))
  }
  // The release this computer was asked to take (wave 6.3.8): one version, or none.
  const [agentPin, showAgentPin] = useShown<string | null>(n.policy.agentPin ?? null, busy, failed)
  const applyAgent = (v: string | null) => {
    showAgentPin(v)
    save(only('agentPin', v ?? undefined))
  }
  const [runners, showRunners] = useShown(n.policy.runners ?? POLICY_DEFAULTS.runners, busy, failed)
  const setRunners = (v: boolean) => {
    showRunners(v)
    save(only('runners', v))
  }
  const [runnersParallel, showRunnersParallel] = useShown(
    parallelOf(n.policy.runnersParallel),
    busy,
    failed,
  )
  const setRunnersParallel = (v: number) => {
    showRunnersParallel(v)
    save(only('runnersParallel', v))
  }
  // ON asks first (the confirmation); OFF is a save like the others.
  const [askingSantree, setAskingSantree] = useState(
    opts.askSantree === true && n.policy.santree !== true,
  )
  // Granted: the question is over, so the switch turns it off again.
  const granted = n.policy.santree === true
  useEffect(() => {
    if (granted) setAskingSantree(false)
  }, [granted])
  const setSantree = (v: boolean) => {
    if (v) {
      setAskingSantree(true)
      return
    }
    setAskingSantree(false)
    showSantree(false)
    save(only('santree', false))
  }

  return {
    busy,
    failed,
    wrong,
    name,
    setName,
    saveName,
    netName,
    setNetName,
    netNameBad,
    saveNetName,
    ports,
    setPort,
    portBad,
    savePort,
    providerOf,
    saveProvider,
    changeModel,
    workdir,
    setWorkdir,
    saveWorkdir,
    awake,
    setAwake,
    claude,
    setClaude,
    alertLink,
    setAlertLink,
    agentPin,
    applyAgent,
    runners,
    setRunners,
    runnersParallel,
    setRunnersParallel,
    santree,
    setSantree,
    askingSantree,
    closeSantree: () => setAskingSantree(false),
  }
}
