// The GitHub App installation token, as the host's minter publishes it
// (daedalus-github-token, every 30 minutes and on request) into a read-only
// mount. The App's private key never reaches this container; this file is the
// most it ever holds — a one-hour token scoped to the App's permissions
// (lib/github-app.ts `GITHUB_APP_PERMISSIONS`). Server-only, and the token
// must never be logged, returned in an error, or sent to the browser
// (`publicInstallation`).

type GithubInstallationState = 'ok' | 'not-installed' | 'error' | 'untrusted'

export type GithubInstallation = {
  version: 1
  state: GithubInstallationState
  reason: string | null
  installationId: number | null
  account: { login: string; id: number } | null
  repositorySelection: string | null
  token: string | null
  expiresAt: string | null
  /** What the minter wanted but the installation was not granted (the token lacks it). */
  missingPermissions: string[]
  mintedAt: string
}
