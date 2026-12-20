import type { Ctx } from '../core/ctx'
import { siteBarFields } from '../lib/module-switch'
import { deployEffect, deployWriter } from '../lib/repo/deploy-gate'
import type { Result } from '../lib/result'
import { type Candidate, compareApply, type MachineSnapshot } from './apply-comparison'
import type { NodesWriter } from './contract/domains/nodes'
import { defineFlow, defineGate, type FlowOutcome } from './flow'

// The one apply implementation.
//
// Both doors — the Apply button's server function (server/registry.ts) and
// the phone's apply (host/api/v1/) — call runApply and only translate
// its outcome into their own response shape, so the two cannot drift.
//
// runSecretApply is the third door, for a vault secret set from Settings
// (core/settings/cloudflare-token.ts, core/settings/github-app.ts). It shares
// the lock and the busy checks, and differs in one rule: it is always its own
// Apply.
//
// The lock and the order of the steps are host/flow.ts's; the root helper
// runs one Apply at a time.
// What is here is what an Apply IS: what it carries, and when there is nothing
// to carry.

/**
 * `noop` is runApply's, `pending` is runSecretApply's; one union because
 * the doors that render a refusal do not care which flow it came from. The
 * `code` is the word a machine caller branches on: the MCP tool puts it in
 * front of the sentence, and the button shows only the sentence.
 */
export type ApplyOutcome = FlowOutcome<
  { changed: { name: string; fields: string[] }[] },
  'noop' | 'pending'
>

type WithCtx = { ctx: Pick<Ctx, 'controller'>; observeRunning?: (phase: string) => void }

// ONE gate for both flows below: they start the same verb, so a secret's Apply
// and a registry Apply must refuse each other.
const gate = defineGate({
  readStatus: async (input: WithCtx) => {
    const status = await (await import('./apply')).readApplyStatus(input.ctx)
    if (status.state === 'running') input.observeRunning?.(status.phase)
    return status
  },
  running: (inFlight) => `an apply is already running (${inFlight.phase})`,
})
/**
 * What an Apply would carry right now: app drift, site-document edits and the
 * machines. The one definition — the Apply bar (host/pending-apply.ts), the
 * preview and both flows below all read it.
 */
export async function currentChanges() {
  const { listApps } = await import('../lib/repo/apps')
  const { driftOf } = await import('../lib/apps/manifest-map')
  const { manifestEntries } = await import('./nix-manifest')

  const records = await listApps()
  const manifest = new Map((await manifestEntries()).map((m) => [m.name, m]))

  const secretsMoved = await secretChanges()
  const appChanges = records
    .filter((r) => !r.managedInNix)
    .map((r) => ({
      name: r.name,
      fields: [
        ...driftOf(r, manifest.get(r.name)),
        ...(secretsMoved.has(r.name) ? ['secrets'] : []),
      ],
    }))
    .filter((c) => c.fields.length > 0)

  // The site document rides the same Apply: one rebuild for everything that
  // changed, in whichever file. Its changes are listed under the name `site`
  // so the bar can say what they are beside the apps.
  const { makeCtx } = await import('../core/ctx')
  const { siteEdit } = await import('../core/site')
  const { readModulesFile } = await import('../core/site/module-settings')
  const { networkApply } = await import('../core/site/network-edit')
  const siteCtx = await makeCtx()
  const [site, modules, network] = await Promise.all([
    siteEdit(siteCtx),
    readModulesFile(),
    networkApply(siteCtx),
  ])

  // The machines ride it too: nodes.json is rendered from the nodes table
  // every Apply, and counts as a change when its bytes differ from the
  // committed file — a join, a rename, a provider switched on or off.
  let machines: MachineSnapshot | undefined
  const nodesFile = await nodesChange((input) => {
    machines = input
  })

  const changed = [
    ...appChanges,
    // The switches field is one entry in `changes` and several words on the
    // bar: "n8n off" says more than the field's name.
    ...(site.changes.length > 0
      ? [
          {
            name: 'site',
            fields: siteBarFields(site.changes, site.moduleChanges),
          },
        ]
      : []),
    // network.json rides it too, when the draft edits it (core/site/network-edit.ts):
    // its words, or the one reason it cannot be written.
    ...(network.planned === null
      ? []
      : [
          {
            name: 'network',
            fields:
              typeof network.planned === 'string' ? [network.planned] : network.planned.fields,
          },
        ]),
    ...(nodesFile.changed ? [{ name: 'nodes', fields: nodesFile.fields }] : []),
  ]

  const compare = (
    ctx: WithCtx['ctx'],
    source: 'bar' | 'preview' | 'apply',
    running: string | null,
    blocked: string | null,
    candidate?: Candidate,
  ) => {
    if (machines)
      compareApply(
        ctx,
        source,
        {
          records,
          site,
          machines,
          manifest,
          secretsMoved,
          changed,
          modules,
          network: { file: network.file, edit: network.member ?? null },
        },
        running,
        blocked,
        candidate,
      )
  }
  return { records, site, nodesFile, network, changed, compare }
}

/**
 * nodes.json as this Apply would write it, against the committed one. The
 * fields name the difference in words the bar can show: "gaming-pc joined",
 * "macbook-pro renamed", "gaming-pc offers lemonade".
 */
/**
 * The apps whose committed operator-secrets file (site/vault/apps/<name>-env.sops)
 * is not the one the running generation was built from: added, replaced or
 * removed from the page, which commits at once, and not yet applied. Compared
 * by sha256 against the hashes nix exports (nix/stacks/daedalus/daedalus.nix).
 * A generation older than that export carries no hashes, and then nothing is
 * claimed rather than every app.
 */
export async function secretChanges(): Promise<Set<string>> {
  const { createHash } = await import('node:crypto')
  const { readdir, readFile } = await import('node:fs/promises')
  const { join } = await import('node:path')
  const { env } = await import('./env')
  const { nixApps } = await import('./contract/domains/apps')

  const built = await nixApps()
  const { operatorSecretApps, operatorSecretHashes } = built.data
  const moved = new Set<string>()
  if (!built.available) return moved
  if (operatorSecretApps.length > 0 && Object.keys(operatorSecretHashes).length === 0) return moved

  const dir = join(env.get('SITE_PATH'), 'vault', 'apps')
  const suffix = '-env.sops'
  let files: string[] = []
  try {
    files = (await readdir(dir)).filter((f) => f.endsWith(suffix))
  } catch {
    files = []
  }
  const committed = new Set<string>()
  for (const f of files) {
    const name = f.slice(0, -suffix.length)
    committed.add(name)
    try {
      const sha = createHash('sha256')
        .update(await readFile(join(dir, f)))
        .digest('hex')
      if (operatorSecretHashes[name] !== sha) moved.add(name)
    } catch {
      // Unreadable mid-write: the next look decides.
    }
  }
  for (const name of Object.keys(operatorSecretHashes)) {
    if (!committed.has(name)) moved.add(name)
  }
  return moved
}

/**
 * The machines on the Apply bar.
 *
 * With the Apply as the writer (`legacy`): nodes.json as this Apply would
 * write it, against the committed one. With the controller as the writer
 * (`core`, Daedalus 1.0 wave 6.3.3, host/nodes-file-sync.ts): the committed
 * file must BE the table rendered, or the Apply is blocked until the
 * controller has committed it, and the change is that file against the one
 * the running generation was built from (the `nodes` export). Either way the
 * fields name the difference in words the bar can show: "gaming-pc joined",
 * "macbook-pro renamed", "gaming-pc offers lemonade".
 */
export async function nodesChange(capture?: (input: MachineSnapshot) => void): Promise<{
  text: string | null
  changed: boolean
  fields: string[]
  writer: NodesWriter
}> {
  const { createHash } = await import('node:crypto')
  const { readFile } = await import('node:fs/promises')
  const { join } = await import('node:path')
  const { env } = await import('./env')
  const { nodesForFile } = await import('../lib/repo/nodes')
  const { bindingsOfNodesFile, parseNodesFile, renderNodesFile, renderNodesFileV1 } = await import(
    '../lib/nodes-file'
  )
  const { nodesExport } = await import('./contract/domains/nodes')

  const exported = await nodesExport()
  const writer = exported.writer
  // What the comparison measures the machines from under the controller's writer.
  const core =
    writer === 'core'
      ? { core: { sha256: exported.built.sha256, nodes: exported.built.nodes as unknown } }
      : {}
  const wanted = await nodesForFile()
  // Every legacy registry Apply includes nodes.json, even for unrelated edits.
  // Keep the preview usable but never give the writer replacement bytes
  // when we cannot understand the file it would overwrite.
  const blocked = (reason: string) => ({ text: null, changed: true, fields: [reason], writer })
  let committedText: string | null = null
  try {
    committedText = await readFile(join(env.get('SITE_PATH'), 'nodes.json'), 'utf8')
  } catch (error) {
    if (!(error instanceof Error && 'code' in error && error.code === 'ENOENT')) {
      capture?.({ rows: wanted, nodes: 'unreadable', ...core })
      return blocked('Cannot read nodes.json. Check file access before applying.')
    }
  }
  // The model bindings are the controller's (placement.assign): carried
  // from the committed file, never decided here.
  const text = renderNodesFile(wanted, bindingsOfNodesFile(committedText))
  capture?.({
    rows: wanted,
    nodes: committedText === null ? 'missing' : { read: committedText },
    ...core,
  })
  // No file and no machines say the same thing to nix (platform/site.nix
  // reads the file only when it exists), so a box that never enrolled one
  // is not forever one Apply behind.
  // A schema 1 file of the same machines is the table too, until the
  // controller's next write migrates it.
  const asTable =
    committedText === text ||
    committedText === renderNodesFileV1(wanted) ||
    (committedText === null && wanted.length === 0)

  // What the change is measured from: the committed file (legacy), or the
  // built one (core).
  let beforeNodes: unknown = []
  if (writer === 'core') {
    if (!asTable) {
      return blocked(
        'nodes.json does not hold the machines yet: the controller commits it after each change. Try again in a moment.',
      )
    }
    const sha =
      committedText === null
        ? null
        : createHash('sha256').update(committedText, 'utf8').digest('hex')
    if (exported.built.sha256 === sha) return { text, changed: false, fields: [], writer }
    beforeNodes = exported.built.nodes
  } else {
    if (asTable) return { text, changed: false, fields: [], writer }
    if (committedText !== null) {
      try {
        beforeNodes = (JSON.parse(committedText) as { nodes?: unknown }).nodes
      } catch {
        beforeNodes = null
      }
    }
  }

  let before = new Map<string, { name: string; providers: string[] }>()
  try {
    before = new Map(
      parseNodesFile({ schemaVersion: 1, nodes: beforeNodes }).nodes.map((n) => [
        n.id,
        { name: n.name, providers: Object.keys(n.providers).sort() },
      ]),
    )
    if (writer === 'legacy' && committedText !== null) parseNodesFile(JSON.parse(committedText))
  } catch {
    return blocked(
      'Invalid or unsupported nodes.json. Check the file and engine version before applying.',
    )
  }
  const fields: string[] = []
  for (const n of wanted) {
    const was = before.get(n.id)
    const offers = Object.entries(n.providers)
      .filter(([, p]) => p.offer)
      .map(([k]) => k)
      .sort()
    if (was === undefined) {
      fields.push(`${n.name} joined${offers.length > 0 ? ` (offers ${offers.join(', ')})` : ''}`)
      continue
    }
    if (was.name !== n.name) fields.push(`${was.name} renamed ${n.name}`)
    for (const k of offers) if (!was.providers.includes(k)) fields.push(`${n.name} offers ${k}`)
    for (const k of was.providers)
      if (!offers.includes(k)) fields.push(`${n.name} stops offering ${k}`)
  }
  for (const [id, was] of before) {
    if (!wanted.some((n) => n.id === id)) fields.push(`${was.name} left`)
  }
  if (fields.length === 0) fields.push(`${String(wanted.length)} nodes`)
  return { text, changed: true, fields, writer }
}

export async function commitSwitch(): Promise<boolean> {
  const { readSetting, SETTING_KEYS } = await import('../lib/repo/settings')
  // Whether the host commits the write under site/ — the same switch the
  // Site tab sets. Off means staged and left to the operator.
  return (
    (await readSetting(SETTING_KEYS.siteCommit, (v): v is boolean => typeof v === 'boolean')) ??
    false
  )
}

type ApplyInput = WithCtx & { actor: string }

const apply = defineFlow<
  ApplyInput,
  { changed: { name: string; fields: string[] }[] },
  'noop' | 'unavailable'
>(gate, {
  prepare: async ({ ctx, actor }) => {
    const { registryFormat } = await import('./site-registry')
    const { startApply, summarise } = await import('./apply')
    const { renderExport, exportRegistry } = await import('../lib/apps/desired')
    const { renderSiteMeta } = await import('../core/site')

    // With the controller as the writer of nodes.json, the table goes to it
    // first, so the file this Apply rebuilds from is the table as it is now.
    const { nodesExport } = await import('./contract/domains/nodes')
    if ((await nodesExport()).writer === 'core') {
      const { syncNodesFile } = await import('./nodes-file-sync')
      await syncNodesFile(ctx, actor)
    }

    const { records, site, nodesFile, network, changed, compare } = await currentChanges()
    const nodesText = nodesFile.text
    if (nodesText === null) {
      compare(ctx, 'apply', null, nodesFile.fields.join(' '))
      return { ok: false, code: 'unavailable', reason: nodesFile.fields.join(' ') }
    }
    if (typeof network.planned === 'string') {
      compare(ctx, 'apply', null, network.planned)
      return { ok: false, code: 'unavailable', reason: network.planned }
    }
    if (changed.length === 0) {
      compare(ctx, 'apply', null, null)
      return { ok: false, code: 'noop', reason: 'nothing to apply' }
    }

    return {
      ok: true,
      value: { changed },
      publish: async () => {
        const { managed, policy } = await registryFormat()
        const candidate = {
          // Finished files, not data structures: the host agent writes these
          // bytes verbatim and never parses them. apps.json and nodes.json
          // always — their renders are idempotent and the agent reports
          // no-change; site.json only when its desired document differs from
          // the committed one; README.md and daedalus.json always — the README
          // is rendered from the document, and the point of the stamp is that
          // every write into the directory says which engine made it.
          files: {
            'apps.json': renderExport(exportRegistry(records, managed, policy), managed),
            'nodes.json': nodesText,
            ...(site.changes.length > 0 ? { 'site.json': site.render.after } : {}),
            ...(network.planned === null || typeof network.planned === 'string'
              ? {}
              : { 'network.json': network.planned.render }),
            ...(await renderSiteMeta(site.desired, actor)),
          },
          summary: summarise(changed),
        }
        const commit = await commitSwitch()
        // With the controller as the writer its commit IS the file: an Apply
        // that carried one would put back what this rendered, however long
        // ago (host/apply.sh skips it as well). The comparison sees what is
        // sent, as the controller would send it.
        const { 'nodes.json': _committed, ...files } = candidate.files
        const sent = nodesFile.writer === 'core' ? { ...candidate, files } : candidate
        compare(ctx, 'apply', null, null, sent)
        const started = await startApply(ctx, { ...sent, actor, commit })
        return started.ok ? started.id : started
      },
    }
  },
})

const legacyApply = deployWriter('apply', runApplyActive)

export async function runApply(ctx: Pick<Ctx, 'controller'>, actor: string): Promise<ApplyOutcome> {
  const { env } = await import('./env')
  if (env.get('DAEDALUS_DEPLOY_GENERATION') !== 'rust') return legacyApply(ctx, actor)
  const { applyByController } = await import('./contract/domains/apply')
  if (!(await applyByController()))
    return {
      ok: false,
      code: 'unavailable',
      reason: 'The deployment registry requires controller Apply.',
    }
  return controllerApply(ctx, actor, true)
}

async function runApplyActive(ctx: Pick<Ctx, 'controller'>, actor: string): Promise<ApplyOutcome> {
  const { applyByController } = await import('./contract/domains/apply')
  return (await applyByController()) ? controllerApply(ctx, actor) : apply({ ctx, actor })
}

/**
 * The Apply with the controller as its planner (`fleet.daedalus.applyOwner =
 * "rust"`, wave 6.5.4): the same gate, the machines handed over first as
 * `prepare` does, then `apply.run`, which reconciles the last operation,
 * plans, approves and starts it. Its answer is translated into this flow's
 * outcome, so every door's shape is the one it always was.
 */
function controllerApply(
  ctx: Pick<Ctx, 'controller'>,
  actor: string,
  owned = false,
): Promise<ApplyOutcome> {
  return gate.serialised(async (): Promise<ApplyOutcome> => {
    const busy = await gate.blocked({ ctx })
    if (busy !== null) return busy
    const { nodesExport } = await import('./contract/domains/nodes')
    if ((await nodesExport()).writer === 'core') {
      const { syncNodesFile } = await import('./nodes-file-sync')
      await syncNodesFile(ctx, actor)
    }
    // The controller may wait on the rebuild lock to reconcile, and on the
    // helper to start the run.
    const start = () => ctx.controller.call('apply.run', { actor }, { waitMs: 150_000 })
    const r = owned
      ? await start()
      : await deployEffect(
          'apply',
          start,
          (r) => r.outcome !== 'unavailable' && (r.outcome !== 'started' || r.id !== null),
        )
    if (r.outcome === 'started' && r.id !== null) return { ok: true, id: r.id, changed: r.changed }
    if (r.outcome === 'started') return { ok: false, code: 'unavailable', reason: 'no run id' }
    return { ok: false, code: r.outcome, reason: r.reason }
  })
}

/**
 * Throw away what an Apply would carry, back to what the last one built.
 *
 * The site draft is dropped; an app edited since that build gets the build's
 * manifest entry back (`revertApp`). Two kinds of change are not edits and
 * stay, named in `kept`: an app created since the last Apply (discarding it
 * would mean deleting it — its page does that, deliberately), and the
 * machines (nodes.json follows the nodes table, which records machines that
 * joined or were renamed, not a draft). Refused while an Apply runs, since
 * that Apply is writing exactly these records.
 */
export async function discardChanges(
  ctx: Pick<Ctx, 'controller' | 'store'>,
  actor: string,
): Promise<Result<{ discarded: string[]; kept: string[] }>> {
  const { env } = await import('./env')
  if (env.get('DAEDALUS_DEPLOY_GENERATION') !== 'rust') return legacyDiscard(ctx)
  const { discarded, kept, reason } = await ctx.controller.call('apply.discard', { actor })
  return reason === null ? { ok: true, value: { discarded, kept } } : { ok: false, reason }
}

const legacyDiscard = deployWriter('discard', discardChangesActive)

async function discardChangesActive(
  ctx: Pick<Ctx, 'controller' | 'store'>,
): Promise<Result<{ discarded: string[]; kept: string[] }>> {
  const blocked = await gate.blocked({ ctx })
  if (blocked !== null) return { ok: false, reason: blocked.reason }

  const { revertApp } = await import('../lib/repo/apps')
  const { manifestEntries } = await import('./nix-manifest')
  const { draftStore } = await import('../core/site/draft-store')
  // The draft's revision is read BEFORE the changes are: a site edit that
  // lands after this read is not the one being discarded, and survives.
  const drafts = await draftStore(ctx)
  const { revision } = await drafts.read()
  const manifest = new Map((await manifestEntries()).map((m) => [m.name, m]))
  const { changed } = await currentChanges()

  const discarded: string[] = []
  const kept: string[] = []
  let dropped: boolean | null = null
  for (const c of changed) {
    if (c.name === 'site' || c.name === 'network') {
      // One draft holds both (core/site/network-edit.ts): dropped once.
      const what = c.name === 'site' ? 'the site' : 'the network edits'
      if (dropped === null) dropped = await drafts.write(revision, null, 'discard')
      if (dropped) discarded.push(what)
      else kept.push(`${what} (edited while discarding; look again)`)
    } else if (c.name === 'nodes') {
      kept.push('the machines')
    } else {
      const entry = manifest.get(c.name)
      if (entry === undefined || entry.awaitingImage === true) {
        kept.push(`${c.name} (new since the last Apply)`)
      } else {
        await revertApp(c.name, entry)
        discarded.push(c.name)
      }
    }
  }
  return { ok: true, value: { discarded, kept } }
}

export type VaultFile = import('../lib/vault').VaultFile

const pendingReason = (other: { name: string }[]) =>
  `Apply or undo the pending changes first (${other.map((c) => c.name).join(', ')}): replacing a secret is its own Apply.`

async function secretInputs(ctx: Pick<Ctx, 'controller'>) {
  const { env } = await import('./env')
  const owner = env.get('DAEDALUS_DEPLOY_GENERATION')
  if (owner === 'paused') throw new Error('Registry publication is paused.')
  if (owner !== 'rust') {
    const { changed, site } = await currentChanges()
    return { changed, blocked: null, desired: async () => site.desired }
  }
  const { changed, blocked } = await ctx.controller.call('apply.preview')
  return {
    changed,
    blocked,
    desired: async () => {
      const { decodeSiteDocument } = await import('./contract/domains/site-doc')
      return decodeSiteDocument(JSON.parse((await ctx.controller.call('apply.site')).desired))
    },
  }
}

/**
 * Why a vault secret could not be applied right now, or null when it could.
 *
 * For work that cannot be repeated for free, asked before it starts: creating
 * a GitHub App mints a key, and one minted and then refused here is a key
 * nobody can use. runSecretApply asks again at the moment it writes.
 */
export async function secretApplyBlocker(ctx: Pick<Ctx, 'controller'>): Promise<string | null> {
  const blocked = await gate.blocked({ ctx })
  if (blocked !== null) return blocked.reason
  const inputs = await secretInputs(ctx)
  return inputs.blocked ?? (inputs.changed.length > 0 ? pendingReason(inputs.changed) : null)
}

type SecretApply = WithCtx & {
  actor: string
  secret: { file: VaultFile; name: string; ciphertext: string }
  extraFiles?: Pick<import('./apply').ApplyFiles, 'site.json'>
}

const secretApply = defineFlow<
  SecretApply,
  { changed: { name: string; fields: string[] }[] },
  'pending'
>(gate, {
  prepare: async ({ ctx, actor, secret, extraFiles }) => {
    const { startApply } = await import('./apply')
    const { renderSiteMeta } = await import('../core/site')

    const inputs = await secretInputs(ctx)
    if (inputs.blocked !== null) return { ok: false, code: 'pending', reason: inputs.blocked }
    const other = inputs.changed
    if (other.length > 0) {
      return { ok: false, code: 'pending', reason: pendingReason(other) }
    }

    return {
      ok: true,
      value: { changed: [{ name: 'vault', fields: [secret.name] }] },
      publish: async () => {
        const started = await startApply(ctx, {
          // The README and the stamp ride this door too — every write into the
          // directory records what wrote it. Neither changes the commit's
          // subject: the agent leaves both out of that decision, so this stays
          // `vault: replace …`.
          files: {
            ...extraFiles,
            [secret.file]: secret.ciphertext,
            ...(await renderSiteMeta(await inputs.desired(), actor)),
          },
          summary: `replace ${secret.name}`,
          actor,
          commit: await commitSwitch(),
        })
        return started.ok ? started.id : started
      },
    }
  },
})

/**
 * Replace one vault secret. Always its own Apply: refused while anything else
 * is pending, so a rotation never rides along with an unrelated change (nor an
 * unrelated change with it), and its commit names only which secret moved —
 * never a value, which this function only ever holds as ciphertext.
 *
 * `extraFiles` ride the same request, for a secret whose public half belongs
 * in site.json (the GitHub App's id beside its sealed key): rendered by the
 * caller from the COMMITTED document, since anything pending is refused here.
 */
const legacySecretApply = deployWriter('secret-apply', runSecretApplyActive)

export async function runSecretApply(...args: Parameters<typeof runSecretApplyActive>) {
  const { env } = await import('./env')
  if (env.get('DAEDALUS_DEPLOY_GENERATION') === 'rust') return runSecretApplyActive(...args)
  return legacySecretApply(...args)
}

function runSecretApplyActive(
  ctx: Pick<Ctx, 'controller'>,
  actor: string,
  secret: { file: VaultFile; name: string; ciphertext: string },
  opts?: { extraFiles?: Pick<import('./apply').ApplyFiles, 'site.json'> },
): Promise<ApplyOutcome> {
  return secretApply({
    ctx,
    actor,
    secret,
    ...(opts?.extraFiles === undefined ? {} : { extraFiles: opts.extraFiles }),
  })
}

/**
 * What an Apply would carry right now, WITHOUT publishing anything.
 *
 * The read half of `runApply`, and literally the same `currentChanges()` the
 * write half uses — which is the whole point of exporting it rather than
 * rebuilding the comparison somewhere else. A preview that could disagree with
 * the Apply it previews would be worse than no preview.
 *
 * Nothing here takes the lock or starts anything: two callers previewing at
 * once is a pair of reads. The MCP `apply.preview` tool's body — how an
 * agent sees what it is about to commit to before it calls `apply`.
 */
export async function applyPreview(ctx: Pick<Ctx, 'controller'>): Promise<{
  changed: { name: string; fields: string[] }[]
  /** The site-document fields an Apply would write, if any. */
  site: string[]
  /** Why a new Apply would be refused right now, or null. */
  blocked: string | null
}> {
  const { applyByController } = await import('./contract/domains/apply')
  if (await applyByController()) {
    const p = await ctx.controller.call('apply.preview')
    return { changed: p.changed, site: p.site, blocked: p.blocked }
  }
  let running: string | null = null
  const [{ changed, site, nodesFile, network, compare }, blocker] = await Promise.all([
    currentChanges(),
    gate.blocked({
      ctx,
      observeRunning: (phase) => {
        running = phase
      },
    }),
  ])
  const blocked =
    blocker?.reason ??
    (nodesFile.text === null
      ? nodesFile.fields.join(' ')
      : typeof network.planned === 'string'
        ? network.planned
        : null)
  compare(ctx, 'preview', running, blocked)
  return { changed, site: [...site.changes], blocked }
}
