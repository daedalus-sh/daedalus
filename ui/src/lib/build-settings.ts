import {
  BUILD_ENV_ENTRIES_MAX,
  BUILD_ENV_RAILPACK_RE,
  BUILD_ENV_VALUE_MAX,
  type BuildPublish,
  type BuildStrategy,
  buildEnvNameRefusal,
  railpackValueRefusal,
} from './builds'

// Apps › <name> › Server › Builds: what a request may change. Engine-only
// columns: nix never reads them, so a save here ships nothing
// and lights no Apply bar. Client-safe, so the editors show the same verdicts
// the server enforces. The name and value rules themselves are lib/builds.ts's,
// shared with the request decoder, so a setting that saves is one the host
// takes.

const RAILPACK_KEY_SAYS =
  'RAILPACK_ followed by capital letters, digits and underscores, 64 at most'
export const ENV_ENTRIES_MAX = BUILD_ENV_ENTRIES_MAX
// A value reaches the build as one env line; a newline in it would be a second.
// biome-ignore lint/suspicious/noControlCharactersInRegex: matching control characters is the point.
const CONTROL = /[\x00-\x1f\x7f]/

export type BuildSettingsPatch = {
  buildOnBox?: boolean
  buildStrategy?: BuildStrategy
  buildPublish?: BuildPublish
  railpackEnv?: Record<string, string>
}

/**
 * Why this app may not turn on Build on this box, or null. The builder
 * namespaces cache mounts as `<app>-…`, so a `-` in the name could reach
 * another app's caches, and the host's build.sh refuses the build.
 */
export function boxBuildRefusal(app: string): string | null {
  return app.includes('-')
    ? `${app} cannot build on the home computer: the builder names each app's caches <app>-…, so an app name containing '-' could share another app's. Rename the app to build it here.`
    : null
}

/** Why one Railpack switch would be refused, or null. */
export function envEntryError(key: string, value: string): string | null {
  if (key === '') return 'Every entry needs a name.'
  if (!BUILD_ENV_RAILPACK_RE.test(key)) return `${key} is not a valid name: ${RAILPACK_KEY_SAYS}.`
  const refused = buildEnvNameRefusal(key)
  if (refused !== null) return `${key} is ${refused}.`
  if (value.length > BUILD_ENV_VALUE_MAX) {
    return `${key} is longer than ${String(BUILD_ENV_VALUE_MAX)} characters.`
  }
  if (CONTROL.test(value)) return `${key} holds a line break or control character.`
  const shape = railpackValueRefusal(key, value)
  if (shape !== null) return `${key} must be ${shape}.`
  return null
}

/** Why the whole map would be refused, or null. Entries are checked in order. */
export function envMapError(entries: [string, string][]): string | null {
  if (entries.length > ENV_ENTRIES_MAX) {
    return `At most ${String(ENV_ENTRIES_MAX)} entries.`
  }
  const seen = new Set<string>()
  for (const [k, v] of entries) {
    const e = envEntryError(k, v)
    if (e !== null) return e
    if (seen.has(k)) return `${k} is listed twice.`
    seen.add(k)
  }
  return null
}
