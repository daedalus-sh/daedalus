// A scheduled job in words: what a person calls it, from the name of its unit.

const COPIED: Record<string, string> = {
  home: 'your folders',
  minecraft: 'Minecraft',
  selfhost: 'your apps',
}

const SAID: [RegExp, string | ((m: RegExpExecArray) => string)][] = [
  [/^syncoid-[^-]+-(.+)$/, (m) => `Copy ${COPIED[m[1] ?? ''] ?? m[1] ?? ''} to the other disk`],
  [/^zfs-scrub$/, 'Look for errors on the disks'],
  [/^zfs-snapshot-(.+)$/, (m) => `Keep a moment, ${m[1] ?? ''}`],
  [/^config-bundle$/, 'Save this setup'],
  [/^flake-autoupgrade$/, 'Newer system packages'],
  [/^ddclient$/, 'Update the home address'],
  [/^podman-image-prune$/, 'Clean up old images'],
  [/^podman-image-gc$/, 'Clean up old images'],
  [/^daedalus-build-gc$/, 'Clean up old builds'],
  [/^daedalus-image-freshness$/, 'Look for new versions'],
  [/^daedalus-workspace-sync$/, 'Bring projects up to date'],
  [/^daedalus-env-snapshot$/, 'Read the settings of the apps'],
  [/^daedalus-builds-mounted$/, 'Check the disk of the builds'],
  [/^daedalus-deploy-grant$/, 'Renew the key that deploys'],
  [/^daedalus-feeds-actions-grant$/, 'Renew the key for GitHub runs'],
  [/^daedalus-feeds-grant$/, 'Renew the key for release notes'],
  [/^daedalus-(.+)-snapshot$/, (m) => `Read the ${words(m[1] ?? '')}`],
  [/^daedalus-github-token$/, 'Renew the GitHub key'],
  [/^(.+)-fence-check$/, (m) => `Check the fence of ${words(m[1] ?? '')}`],
  [/^(.+)-daily$/, (m) => `${first(words(m[1] ?? ''))}, daily`],
  [/^daedalus-(.+)$/, (m) => first(words(m[1] ?? ''))],
]
const words = (s: string): string => s.replaceAll('-', ' ')
const first = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1)

export function jobName(unit: string): string {
  for (const [re, say] of SAID) {
    const m = re.exec(unit)
    if (m !== null) return typeof say === 'string' ? say : say(m)
  }
  return first(words(unit))
}
