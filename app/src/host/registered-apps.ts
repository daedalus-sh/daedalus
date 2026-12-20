import { readNixManifest } from './nix-manifest'

// The editable registry as the box last applied it: the controller's ledger,
// exported to site/apps.json by every Apply and read back here from the
// applied registry (NIX_REGISTRY_PATH). The few cross-cutting reads that key
// on an app's name or its two platform switches use it; Node's own registry
// tables are gone (6.8.6). An app saved and not yet applied is absent here,
// as it is from everything the box runs.

export type RegisteredApp = { name: string; litellm: boolean; mail: boolean }

/** Every registry app, by name. Hand-declared (nix) entries are not registry apps. */
export async function registeredApps(): Promise<RegisteredApp[]> {
  const { registry } = await readNixManifest()
  return Object.entries(registry.apps)
    .map(([name, a]) => ({ name, litellm: a.litellm, mail: a.mail ?? false }))
    .sort((a, b) => a.name.localeCompare(b.name))
}

/** The registry apps' names, sorted. */
export async function registeredAppNames(): Promise<string[]> {
  return (await registeredApps()).map((a) => a.name)
}
