import type { ProviderPin } from '../../host/controller/generated'
import { CALENDAR_TAG } from '../release-tags'

// Which of a Lemonade release's assets a machine installs, and the pin the
// box hands its agent for it. Pure: the release list is read on the host
// (host/providers/lemonade-release.ts), the machine's OS from its hello.
//
// The agent downloads only from Lemonade's own GitHub releases, keeps the file
// only at the size and SHA-256 named here (agent/src/node/providers/model.rs
// `ProviderInstallParams::check`), and an asset GitHub publishes without a
// digest is refused rather than installed unchecked.

export const LEMONADE_REPO = 'lemonade-sdk/lemonade'
export const LEMONADE_RELEASES = `https://github.com/${LEMONADE_REPO}/releases/download/`
/** The agent's MAX_INSTALLER: 2 GiB. */
const MAX_INSTALLER = 2 ** 31

/**
 * A pin as the agent would take it, or a throw naming what is wrong: the
 * same rules the agent checks, so a stored pin is one it accepts.
 */
export function checkPin(v: unknown, path: string): ProviderPin {
  if (typeof v !== 'object' || v === null) throw new Error(`${path} must be an object`)
  const { version, url, size, sha256 } = v as Record<string, unknown>
  if (typeof version !== 'string' || !CALENDAR_TAG.test(version)) {
    throw new Error(`${path}.version is not a release tag`)
  }
  const prefix = `${LEMONADE_RELEASES}${version}/`
  if (
    typeof url !== 'string' ||
    !url.startsWith(prefix) ||
    !/^[A-Za-z0-9_+-][A-Za-z0-9._+-]*$/.test(url.slice(prefix.length))
  ) {
    throw new Error(`${path}.url is not one of ${version}'s assets`)
  }
  if (typeof size !== 'number' || !Number.isInteger(size) || size <= 0 || size > MAX_INSTALLER) {
    throw new Error(`${path}.size is not an installer's size`)
  }
  if (typeof sha256 !== 'string' || !/^[0-9a-f]{64}$/.test(sha256)) {
    throw new Error(`${path}.sha256 is not 64 lowercase hex characters`)
  }
  return { version, url, size, sha256 }
}
