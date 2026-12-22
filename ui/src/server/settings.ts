// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  BoxSettings,
  GithubAppApply,
  GithubAppDiscard,
  GithubAppStart,
  GithubAppStatus,
  IntegrationStatus,
  McpTokenRow,
  Result,
  ThemeChoice,
  TokenReplaceOutcome,
  TrustOutcome,
  VercelTokenOutcome,
  ZoneList,
} from '../lib/operation-types'

export const fetchBoxSettings = operation<
  undefined,
  BoxSettings
>('settings.box_settings', 'R')

export const discardGithubPendingApplyFn = operation<
  undefined,
  GithubAppDiscard
>('settings.discard_github_pending_apply', 'W')

export const fetchGithubAppStatus = operation<
  undefined,
  GithubAppStatus
>('settings.github_app_status', 'R')

export const githubInstallLandedFn = operation<
  undefined,
  Result<null>
>('settings.github_install_landed', 'W')

export const fetchIntegrationStatus = operation<
  undefined,
  IntegrationStatus
>('settings.integration_status', 'R')

export const fetchMcpTokens = operation<
  undefined,
  McpTokenRow[]
>('settings.mcp_tokens', 'R')

export const mintMcpTokenFn = operation<
  { label: string; scope: 'read' | 'write' },
  Result<{ row: McpTokenRow; token: string }>
>('settings.mint_mcp_token', 'W')

export const pasteAppKeyFn = operation<
  { pem: string; webhookSecret: string; clientSecret: string },
  GithubAppApply
>('settings.paste_app_key', 'W')

export const replaceCloudflareTokenFn = operation<
  { token: string },
  TokenReplaceOutcome
>('settings.replace_cloudflare_token', 'W')

export const replaceVercelTokenFn = operation<
  { token: string },
  VercelTokenOutcome
>('settings.replace_vercel_token', 'W')

export const retryGithubApplyFn = operation<
  undefined,
  GithubAppApply
>('settings.retry_github_apply', 'W')

export const revokeMcpTokenFn = operation<
  { id: string },
  Result<null>
>('settings.revoke_mcp_token', 'W')

export const saveTheme = operation<
  ThemeChoice,
  ThemeChoice
>('settings.save_theme', 'W')

export const startGithubAppFn = operation<
  { name: string; replace?: boolean },
  GithubAppStart
>('settings.start_github_app', 'W')

export const testOidcIssuerFn = operation<
  { issuer: string },
  Result<{ authorizationEndpoint: string }>
>('settings.test_oidc_issuer', 'W')

export const fetchTheme = operation<
  undefined,
  ThemeChoice
>('settings.theme', 'R')

export const fetchTimezones = operation<
  undefined,
  string[]
>('settings.timezones', 'R')

export const trustAccountFn = operation<
  { login: string },
  TrustOutcome
>('settings.trust_account', 'W')

export const trustInstallationFn = operation<
  { installationId: number },
  TrustOutcome
>('settings.trust_installation', 'W')

export const untrustAccountFn = operation<
  { id: number },
  TrustOutcome
>('settings.untrust_account', 'W')

export const fetchZones = operation<
  undefined,
  ZoneList
>('settings.zones', 'R')
