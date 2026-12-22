// Renders the site directory's files — the exact bytes that land in it.
//
// The division of labour: the host agent copies bytes and stages them, and
// every decision about SHAPE is application logic, where it can be typed and
// tested. apply.sh never builds JSON.
//
// What this file is: the box's own description of itself, in the one format
// that is not code, and the source nix builds the site constants from
// (nix/platform/site.nix). The very first one is written FROM what the running
// system says (the /export domains and the env binds daedalus.nix makes —
// `siteDocument` below); every later one from the edited document
// (core/site/index.ts).
//
// Formatting is load-bearing, like the registry's: two spaces, trailing
// newline, keys in a stable order, so that changing one setting later
// produces a one-line diff in a repository a human reads.

/** The GitHub App this box created. Identifiers only: its private key, webhook
    secret and client secret are sealed in the vault, never in this file. */
export type SiteGithubApp = {
  id: number
  slug: string
  clientId: string
  htmlUrl: string
  owner: string
  ownerId: number
}

/**
 * An account or org besides the owner whose installation of the App the box
 * trusts: the token minter gives it a read-only token, which is how its Pages
 * sites reach the off-box list. Keyed by numeric id — a login can be renamed
 * and a new account can take the old name; the login is kept for the page.
 */
export type SiteTrustedAccount = { login: string; id: number }

export type SiteDocument = {
  schemaVersion: 1
  identity: {
    hostname: string
    baseDomain: string
    /** The control plane answers at `https://<controlPlane>.<baseDomain>`. '' = not written yet. */
    controlPlane: string
    /** The label before a rename, served beside the new one until it is confirmed. */
    controlPlanePrevious: string | null
    timezone: string
    /** The GitHub account the app repos live under. */
    owner: string
    operator: { user: string; group: string }
  }
  network: {
    lanIp: string
    interface: string | null
    gateway: string | null
    wanHost: string
    ddns: { host: string; interval: string }
    dhcp: { active: boolean; router: string; start: string; end: string; leaseTime: string }
    dnsUpstreams: string[]
    /** When the network restarts every night, HH:MM; blank when it does not. Nix ignores it. */
    dailyResetAt: string
  }
  mail: { sender: string; alertTo: string }
  /** Identifiers, not credentials — the ids in every dash.cloudflare.com URL.
      The API token is sealed in the vault by the controller (6.5.6). */
  cloudflare: { accountId: string; zoneId: string; tunnelId: string }
  /** Absent means no App, the same as `app: null`. No settings tab edits
      `app`: it is carried from the committed document, and only the
      App-creation callback writes a new one. `trustedAccounts` is edited from
      Settings › Accounts (core/site/trusted-accounts.ts). */
  github?: { app: SiteGithubApp | null; trustedAccounts: SiteTrustedAccount[] }
  /**
   * The switch of the break-glass local login, retired in 6.4.5: nothing
   * reads it now, and the controller's recovery key and console code are the
   * way back in. Still decoded so a site.json that carries it stays valid; it
   * goes with the old client's removal. Nix does not read it.
   */
  auth?: { localLogin: boolean }
  /**
   * The identity provider the Node app signed people in with. Nothing reads or
   * edits it since wave 6.10.2; still decoded so a site.json that carries it
   * stays valid. Absent and all blank are the same document, and the renderer
   * drops the block then.
   */
  oidc: { issuer: string; clientId: string; name: string }
  /**
   * How this box is developed on, as opposed to run. `engineOverride` on
   * builds every Apply from the engine clone on this box
   * (`--override-input daedalus path:<clone>`, lock untouched) and activates
   * it with `nixos-rebuild test` — never `switch` — and the image and engine
   * updaters refuse to run, because a pin moved under an override would name
   * a rev nothing is running. A switch, not a path: the clone is the one nix
   * names (apply.sh ENGINE_CLONE), because whatever this document named, root
   * would evaluate. Nix does not read it; the host agents do (host/lib.sh
   * `site_engine_override`). Absent and `{ engineOverride: false }` are the
   * same document, and the renderer drops the block while it holds that.
   */
  developer: { engineOverride: boolean }
  /**
   * Which configured git identity the box's own commits are made as: every
   * Apply, secret and update. `box` is `daedalus <mail sender>`;
   * `operator` is `fleet.operator.gitName` / `gitEmail`. The document names a
   * choice, never a name or an address: the host agents resolve it against
   * values nix baked into them (host/lib.sh `commit_as_operator`), so a planted
   * value can only pick one of the two. Who pressed the button stays in the
   * commit body either way. Nix does not read it; absent and
   * `{ author: 'box' }` are the same document, and the renderer drops the
   * block while it holds that.
   */
  commits: { author: CommitAuthor }
  /**
   * The module switches as moved from a page, and nothing else: `enabled.<id>` is
   * what `fleet.modules.<id>.enable` becomes on the next Apply, at a
   * priority the host's own files yield to. An id absent here keeps the
   * host's word. A structural module (the engine's spine plus what the host
   * adds) is refused here before it can reach nix, where it is an assertion.
   * Absent and `{ enabled: {} }` are the same document.
   *
   * `web.<webApp>` is the same idea for where a module's hostnames answer:
   * `label` becomes `fleet.webApps.<webApp>.hostname` as `<label>.<domain>`
   * and `public` becomes its `exposeRemotely`, each at the same priority. A
   * null field keeps the host's word, and a webApp with both null leaves
   * the document. Keyed by the webApp, not the module: a module publishes
   * several (grafana and prometheus are one), and nix reads it per webApp.
   *
   * `players.<id>` is a game server's whole roster, not an override: who may
   * join and who may run commands, each resolved from the vendor before it
   * was written (core/site/players.ts). Nix hands it to the stack as
   * `fleet.site.players.<id>`. Where it is silent the module's settings in
   * modules.json hold the roster (core/site/module-settings.ts), so an empty
   * list stays in the document: it is "nobody" over them.
   *
   * `hiddenProjects.<id>` is the projects a coding-agent server keeps out of
   * its list (core/site/hidden-projects.ts): workspace roots, every other one
   * shown. Nix hands it to the stack as `fleet.site.hiddenProjects.<id>`, with
   * the module settings' list where it is silent, as for a roster.
   *
   * With the controller as the writer of these keys (wave 6.5.5,
   * `fleet.daedalus.modulesWriter = "core"`) the member stays in the draft's
   * document, where the pages write it, and never reaches the file: the
   * controller's Apply moves each key to modules.json (`enabled`, and the
   * settings `players`, `hiddenProjects` and `label`) or network.json (reach),
   * and renderSiteFile leaves it out (`withModules: false`).
   */
  modules: {
    enabled: Record<string, boolean>
    web: Record<string, SiteWebOverride>
    players: Record<string, SitePlayer[]>
    hiddenProjects: Record<string, string[]>
  }
}

/** The git identities the box can commit as (`commits.author`). */
export const COMMIT_AUTHORS = ['box', 'operator'] as const
export type CommitAuthor = (typeof COMMIT_AUTHORS)[number]

/** One published hostname as the operator moved it (core/site/switches.ts). */
type SiteWebOverride = { label: string | null; public: boolean | null }

/** One account on a game server's roster. `uuid` is dashed and lower-case. */
type SitePlayer = { name: string; uuid: string; op: boolean }
