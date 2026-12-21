// Which apps' operator secrets moved since the running generation was
// built: the `moved` the controller's Apply reads through
// /api/controller/apply-inputs (host/apply-inputs.ts). Out of the app's
// Apply flow, which the controller replaced in 6.5.6.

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
