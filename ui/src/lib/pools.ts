import type { DatasetFacts, ZpoolFacts } from './dashboard/host-facts'

/** What a disk's pool is called here: the one the server starts from, the one with the media. */
export function poolName(
  pool: Pick<ZpoolFacts, 'name'>,
  datasets: readonly Pick<DatasetFacts, 'name'>[],
): string {
  const has = (re: RegExp) =>
    datasets.some((d) => d.name.startsWith(`${pool.name}/`) && re.test(d.name))
  if (has(/\/(root|nix)$/)) return 'System disk'
  return has(/\/(tv|media|movies|photos)$/) ? 'Media disk' : pool.name
}

/** Past this a disk is nearly full, and slower. */
export const FULL = 80
