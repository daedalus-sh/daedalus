import { fetchTools } from '../../server/tools'
import { live } from '../live'

/** The list and every computer's word on it, read once for all that show it. */
export const useTools = live(fetchTools, 10_000)
