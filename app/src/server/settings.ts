import type {
  BoxSettings,
  GithubAppApply,
  GithubAppDiscard,
  GithubAppStart,
  GithubAppStatus,
  IntegrationStatus,
  ZoneList,
} from '../core/settings/types'
import type { TrustOutcome } from '../lib/apps/replies'
import { asValidator, bool, int, is, obj, optional, str, withMessage } from '../lib/contract/decode'
import { strMax } from '../lib/contract/fields'
import { controllerOwned } from '../lib/controller-owned'
import { isMcpScope, type McpTokenRow } from '../lib/mcp'
import type { Result } from '../lib/result'
import { isThemeChoice, presetById, type ThemeChoice } from '../lib/theme'
import { adminFn, readFn } from './fn'

// Server functions behind Settings: the read-only facts (core/settings), the
// live integration checks, the secrets set from the UI (the Cloudflare token,
// the GitHub App and the accounts it trusts) and the preferences — theme, MCP tokens, the
// admins switch. Values in the preference store never reach the site repo and
// never trigger a rebuild — see the `settings` table comment in
// host/schema.ts for where that line is drawn.
//
// The controller serves the box's facts, the integration checks, the zones,
// the two token replacements, the timezones and the theme since 6.5.6
// (agent/src/service/web/site.rs, deploy/site_state/): those keep their
// validators and their answers' shapes for the browser's calls.

type TokenReplaceOutcome = Result<{ id: string; zones: string[] }>
type VercelTokenOutcome = Result<{ id: string; user: string }>

export const fetchBoxSettings = readFn.handler(
  async (): Promise<BoxSettings> => controllerOwned('settings.box_settings'),
)

export const fetchIntegrationStatus = readFn.handler(
  async (): Promise<IntegrationStatus> => controllerOwned('settings.integration_status'),
)

/**
 * General's deferred half: the zones the Cloudflare API token can see, for
 * the domain picker. It asks Cloudflare, so the tab renders its facts first
 * and this streams in behind them.
 */
export const fetchZones = readFn.handler(
  async (): Promise<ZoneList> => controllerOwned('settings.zones'),
)

/**
 * Settings › Integrations › Cloudflare › Replace token. The token is checked
 * against Cloudflare by the controller's reader and handed to Apply as
 * ciphertext; it is never stored, logged or sent back.
 */
export const replaceCloudflareTokenFn = adminFn
  .validator(asValidator(withMessage(obj({ token: str }), 'expected a token')))
  .handler(
    async (): Promise<TokenReplaceOutcome> => controllerOwned('settings.replace_cloudflare_token'),
  )

/**
 * Settings › Integrations › GitHub › installations: trust the account behind
 * an installation the minter reported, or stop trusting one
 * (core/site/trusted-accounts.ts). Site edits, applied with the next Apply.
 */
export const trustInstallationFn = adminFn
  .validator(asValidator(withMessage(obj({ installationId: int }), 'expected an installation id')))
  .handler(async (): Promise<TrustOutcome> => controllerOwned('settings.trust_installation'))

export const trustAccountFn = adminFn
  .validator(asValidator(withMessage(obj({ login: str }), 'expected an account name')))
  .handler(async (): Promise<TrustOutcome> => controllerOwned('settings.trust_account'))

export const untrustAccountFn = adminFn
  .validator(asValidator(withMessage(obj({ id: int }), 'expected an account id')))
  .handler(async (): Promise<TrustOutcome> => controllerOwned('settings.untrust_account'))

/**
 * Settings › Integrations › Vercel: the token the off-box list reads Vercel
 * with, checked then sealed for site/vault/ by the controller; never
 * stored, logged or sent back.
 */
export const replaceVercelTokenFn = adminFn
  .validator(asValidator(withMessage(obj({ token: str }), 'expected a token')))
  .handler(
    async (): Promise<VercelTokenOutcome> => controllerOwned('settings.replace_vercel_token'),
  )

/**
 * Settings › Integrations › GitHub App (core/settings/github-app.ts). The
 * page gets the manifest and state to POST to github.com, and ids back; the
 * App's key and secrets only ever reach the server, and leave it as ciphertext.
 */
export const fetchGithubAppStatus = readFn.handler(
  async (): Promise<GithubAppStatus> => controllerOwned('settings.github_app_status'),
)

const githubAppStart = withMessage(
  obj({
    name: withMessage(strMax(200), 'expected an App name'),
    replace: withMessage(optional(bool, false), 'expected replace to be true or false'),
  }),
  'expected an App name',
)

export const startGithubAppFn = adminFn
  .validator(asValidator(githubAppStart))
  .handler(async (): Promise<GithubAppStart> => controllerOwned('settings.start_github_app'))

// The messages name the field, never its value.
const githubAppKey = withMessage(
  obj({
    pem: withMessage(strMax(16_384), 'expected a private key'),
    webhookSecret: withMessage(strMax(1024), 'expected a webhook secret'),
    clientSecret: withMessage(strMax(1024), 'expected a client secret'),
  }),
  'expected a private key',
)

export const pasteAppKeyFn = adminFn
  .validator(asValidator(githubAppKey))
  .handler(async (): Promise<GithubAppApply> => controllerOwned('settings.paste_app_key'))

export const retryGithubApplyFn = adminFn.handler(
  async (): Promise<GithubAppApply> => controllerOwned('settings.retry_github_apply'),
)

/**
 * Forget a created App's pending Apply. The enabled flag is checked in
 * core/settings/github-app.ts, like every other App mutation.
 */
export const discardGithubPendingApplyFn = adminFn.handler(
  async (): Promise<GithubAppDiscard> => controllerOwned('settings.discard_github_pending_apply'),
)

/**
 * Where GitHub's setup redirect lands after the App is installed or its
 * repositories change. The query's installation_id is never read — anyone can
 * type one into a link — so all this does is ask the host's minter to look
 * now; the minter finds the installation on its own.
 */
export const githubInstallLandedFn = adminFn.handler(
  async (): Promise<Result<null>> => controllerOwned('settings.github_install_landed'),
)

/** The zone names this system's tzdata carries: the timezone picker's list. */
export const fetchTimezones = readFn.handler(
  async (): Promise<string[]> => controllerOwned('settings.timezones'),
)

export const fetchTheme = readFn.handler(
  async (): Promise<ThemeChoice> => controllerOwned('settings.theme'),
)

// Kept as a plain check rather than a decoder: it is two refusals in order,
// the second (an unknown preset) a lookup no field decoder expresses.
export const saveTheme = adminFn
  .validator((data: unknown): ThemeChoice => {
    if (!isThemeChoice(data)) throw new Error('not a theme choice')
    // Reject an unknown preset id here rather than storing it and falling
    // back on every read: a preference the UI cannot show as selected is
    // indistinguishable from one that did not save.
    if (presetById(data.presetId).id !== data.presetId) throw new Error('unknown preset')
    return { presetId: data.presetId, scheme: data.scheme }
  })
  .handler(async (): Promise<ThemeChoice> => controllerOwned('settings.save_theme'))

// ── Settings › Developer › MCP tokens ──────────────────────────────────────
//
// The credentials that reach /mcp. Since 6.9.5 the controller alone holds
// them (agent/src/service/web/mcp/settings.rs): these three are its door, at
// `rust` in site/dispatch.json, and the controller answers them before the
// app is asked. The app holds no token table, so a host that routes them here
// is told so. The VALUE of a minted token is returned exactly once, by the
// controller, and the panel shows it once and then forgets it too.

const NO_TOKENS =
  'MCP tokens live in the controller (6.9.5): this host does not route Settings › MCP tokens to it.'

export const fetchMcpTokens = readFn.handler(async (): Promise<McpTokenRow[]> => [])

const mcpTokenRequest = withMessage(
  obj({
    label: withMessage(str, 'expected a label'),
    scope: withMessage(is(isMcpScope, 'a scope'), 'scope must be read or write'),
  }),
  'expected a label and a scope',
)

/** Mint a token. The one call in this app whose response is a secret. */
export const mintMcpTokenFn = adminFn.validator(asValidator(mcpTokenRequest)).handler(
  async (): Promise<Result<{ row: McpTokenRow; token: string }>> => ({
    ok: false,
    reason: NO_TOKENS,
  }),
)

/** Revoke a token. The row stays, so its label still explains what it wrote. */
export const revokeMcpTokenFn = adminFn
  .validator(asValidator(withMessage(obj({ id: str }), 'expected a token id')))
  .handler(async (): Promise<Result<null>> => ({ ok: false, reason: NO_TOKENS }))

const issuerForm = withMessage(obj({ issuer: strMax(512) }), 'expected an issuer')

/** Settings › Sign-in's Test: asks the issuer's discovery document, and saves nothing. */
export const testOidcIssuerFn = adminFn
  .validator(asValidator(issuerForm))
  .handler(async ({ data, context }) => {
    const { testIssuer } = await import('../core/settings/sign-in')
    return testIssuer(await context.ctx(), data.issuer)
  })
