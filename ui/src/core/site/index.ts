import type { SiteDir, SiteFileStatus } from '../../host/contract/domains/repo'
import type { SiteDocument } from './file'

// The site directory, from this container's side.
//
// site.json is THE SOURCE of the site constants — nix builds from it — so
// this module is where editing it lives. The model is the one
// the app registry already uses: a stored DESIRED document is the editing
// surface, the COMMITTED file is the contract, and the difference between
// them is what an Apply writes. Before any edit the desired document is
// simply the committed one; after an Apply they agree again.
//
//   committed   /site/site.json, mounted read-only (host/contract/domains/site-doc)
//   desired     the `site.draft` preference, or committed when there is none
//   running     what the box was actually built with (the /export domains, via
//               BoxSettings) — the fallback for the very first write, before a
//               site.json exists at all
//
// "Current" on the Site tab is decided by digest, never by content: the host
// publishes a sha256 per managed file; this hashes the bytes it would write.
// Three files are reported without a comparison: apps.json and nodes.json,
// which are not rendered here at all (only an Apply writes them, from their
// tables), and daedalus.json, which is rendered here but carries a timestamp
// — the controller's `site.site_state` compares them (6.5.6). Server-only.

export type SiteFileView = {
  name: 'site.json' | 'apps.json' | 'nodes.json' | 'README.md' | 'daedalus.json'
  status: SiteFileStatus
  /** Byte-identical to what this box would write now. Null = not compared. */
  current: boolean | null
}

export type SiteState = {
  dir: SiteDir
  files: SiteFileView[]
  /** The operator's switch: commit after every write (staging is not optional). */
  commit: boolean
}

/** The fields nix or the host agents source from site.json — the only ones an
    edit may touch. Everything else in the document is still a copy of the
    configuration.

    The list comes first and `SiteField` is read off it, so there is one
    declaration and no hand-kept union a field could be left out of (whose only
    symptom would be a settings input that quietly refuses to save). */
const EDITABLE = [
  'identity.baseDomain',
  'identity.controlPlane',
  'identity.controlPlanePrevious',
  'identity.timezone',
  'network.lanIp',
  'network.interface',
  'network.gateway',
  'network.wanHost',
  'network.dhcp.active',
  'network.dhcp.router',
  'network.dhcp.start',
  'network.dhcp.end',
  'network.dhcp.leaseTime',
  'network.dnsUpstreams',
  // Not sourced by nix: the error summary reads it (host/ops.ts).
  'network.dailyResetAt',
  'mail.sender',
  'mail.alertTo',
  'cloudflare.zoneId',
  // Not sourced by nix — read by the host agents at Apply time (core/site/
  // file.ts). It rides the same draft → Apply path as the rest so that the
  // Apply that sets it is already governed by it, and the one that clears it
  // is the switch back onto the pinned engine.
  'developer.engineOverride',
  // The Node app's identity provider: decoded and kept, read by nothing
  // (core/site/file.ts).
  'oidc.issuer',
  'oidc.clientId',
  'oidc.name',
  // Also read only by the host agents, at commit time — so the Apply that
  // changes it already commits as the identity it chose.
  'commits.author',
  // The module switches (core/site/switches.ts). One field, an object: the
  // bar names each id inside it through `moduleChanges`.
  'modules.enabled',
  // A switch's hostnames and exposure (core/site/switches.ts): one field, an
  // object keyed by webApp, worded per entry the same way.
  'modules.web',
  // A game server's roster (core/site/players.ts), worded per account.
  'modules.players',
  // The projects a coding-agent server keeps out of its list
  // (core/site/hidden-projects.ts), worded per project.
  'modules.hiddenProjects',
  // The accounts besides the owner whose installation of the GitHub App the
  // box trusts (core/site/trusted-accounts.ts), worded per account.
  'github.trustedAccounts',
] as const

/** One field of the document that the UI may edit. Dotted path into SiteDocument. */
export type SiteField = (typeof EDITABLE)[number]

export type SiteEdit = {
  /** The committed document; null before the first write. */
  committed: SiteDocument | null
  /** What an Apply would write now: committed ⊕ draft. */
  desired: SiteDocument
  /** The fields where desired differs from committed. Empty = nothing to apply. */
  changes: SiteField[]
  /** The switches inside `modules.enabled` that differ, in words: "n8n off". */
  moduleChanges: string[]
  /** Rendered bytes, for the diff preview. `before` is null before the first write. */
  render: { before: string | null; after: string }
}

// --- the provenance stamp -------------------------------------------------
//
// daedalus.json answers "which engine wrote this directory, and when" for
// somebody reading the repository's history months later. Every Apply writes
// it, so every write into site/ refreshes it, and nix never reads it.
//
// The one rule the gatherers below all obey: a fact this container cannot
// READ is null. Not a default, not an empty string, not a stale value from a
// snapshot whose producer stopped (file.ts `SiteStamp` says why).
