import { fetchActivity, fetchPlaying, fetchVerdict, fetchWaiting } from '../../server/runs'
import { live } from '../live'

/** How everything is: the one verdict, for Home, its Problems and the bar's dots. */
export const useVerdict = live(fetchVerdict, 60_000)
export const usePlaying = live(fetchPlaying, 15_000)
export const useWaiting = live(fetchWaiting, 60_000)
/** Enough of what happened for Home's few rows, once what is told twice is out. */
export const useActivity = live(() => fetchActivity({ data: { limit: 30 } }), 60_000)
