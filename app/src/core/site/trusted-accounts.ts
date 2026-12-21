import type { SiteGithubApp, SiteTrustedAccount } from './file'

// Which accounts besides the owner the box trusts with its GitHub App.
//
// A public App can be installed by anyone. The host's token minter sees every
// installation, mints read-only tokens only for the accounts listed here
// (site.json `github.trustedAccounts`, rendered by nix as the minter's
// TRUSTED_ACCOUNT_IDS), and publishes the rest as `untrusted` without one —
// which is how an installation shows up on Settings › Accounts asking to
// be trusted. Trusting is picking one of THOSE: an account is only ever added
// from an installation GitHub reported, by its numeric id, so a typo or a
// renamed login can never grant anything. The controller makes every change
// (`settings.trust_account`, `settings.trust_installation`,
// `settings.untrust_account`) as a site edit that lands on the next Apply; this
// is the check the generic site save runs on the list.

/** GitHub's login charset; the value reaches the minter's shell through nix. */
const LOGIN = /^[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})$/

/** Why a list may not be saved, or null. The generic site save runs this too. */
export function trustedAccountsError(value: unknown, app: SiteGithubApp | null): string | null {
  if (!Array.isArray(value)) return 'the trusted accounts are a list'
  const ids = new Set<number>()
  for (const v of value as unknown[]) {
    const a = v as Partial<SiteTrustedAccount> | null
    if (a === null || typeof a !== 'object') return 'each trusted account is { login, id }'
    if (typeof a.login !== 'string' || !LOGIN.test(a.login)) return 'not a GitHub login'
    if (typeof a.id !== 'number' || !Number.isSafeInteger(a.id) || a.id <= 0) {
      return 'a GitHub account id is a positive whole number'
    }
    if (app !== null && a.id === app.ownerId)
      return `${a.login} owns the App; it is trusted already`
    if (ids.has(a.id)) return `${a.login} is listed twice`
    ids.add(a.id)
  }
  return null
}
