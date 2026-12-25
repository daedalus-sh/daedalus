import { countLines } from '../../lib/log-counts'
import type { GatewayData } from '../../modules/ai/data/gateway'
import type { GeneralData } from '../../modules/network/data/general'
import type { BackupsData } from '../../modules/system/data/backups'
import type { DisksData } from '../../modules/system/data/disks'
import type { HostData } from '../../modules/system/data/host'
import type { MemoryData } from '../../modules/system/data/memory'
import type { PoolsData } from '../../modules/system/data/pools'
import type { UpdatesData } from '../../modules/system/data/updates'
import { fetchBuilderNow } from '../../server/builds'
import { fetchModuleBoards } from '../../server/modules'
import { fetchMachinesFn } from '../../server/nodes'
import { fetchActivity, fetchBroke, fetchRuns } from '../../server/runs'
import { fetchSources } from '../../server/sources'
import { live } from '../live'

// What the pages of the home computer read together: each once for all the parts that show it.

/** One page of a module, as its own view reads it. */
const tab = <T>(module: string, name: string, ms = 60_000) =>
  live(
    async () => (await fetchModuleBoards({ data: { module, tab: name } })).data as unknown as T,
    ms,
  )

export const useHost = tab<HostData>('system', 'host', 30_000)
export const useMemory = tab<MemoryData>('system', 'memory')
export const usePools = tab<PoolsData>('system', 'pools', 300_000)
export const useBackups = tab<BackupsData>('system', 'backups', 300_000)
export const useDisks = tab<DisksData>('system', 'disks', 300_000)
export const useDatabases = tab<{ databases?: { sizeBytes: number | null }[] }>(
  'database',
  'postgres',
  300_000,
)
export const useFiles = tab<{ buckets?: { bytes: number | null }[] }>('database', 'garage', 300_000)
export const useNetwork = tab<GeneralData>('network', 'general')
/** Everything that runs. */
export const useRuns = live(fetchRuns, 60_000)
export const useBuilder = live(fetchBuilderNow, 15_000)
/** Every line of the last hour, by level and by where it comes from. */
export const useLastHour = live(
  () => countLines({ source: { home: true }, window: '1h', filter: '' }),
  60_000,
)
export const useGateway = tab<GatewayData>('ai', 'gateway')
/** The sources of models outside the house; null where there is no LiteLLM. */
export const useSources = live(fetchSources, 60_000)
/** The month behind: what did not answer, each address's days, the machine's last day. */
export const useBroke = live(fetchBroke, 300_000)
export const useUpdates = tab<UpdatesData>('system', 'updates', 60_000)
/** This computer as it stands in the list of all: the jobs it does for the others. */
export const useHere = live(async () => (await fetchMachinesFn()).here, 300_000)
/** As much of what happened as one answer holds. */
export const useManyEvents = live(() => fetchActivity({ data: { limit: 200 } }), 300_000)
