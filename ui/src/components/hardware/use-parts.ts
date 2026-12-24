import { client } from '../../lib/client'
import type { KeptParts } from '../../lib/hardware/kept'
import { type Parts, partsOver } from '../../lib/hardware/parts'
import { fetchPartsFn } from '../../server/parts'
import { live } from '../live'

// The parts, for everything that shows one: the app's own, and over them what the person said and
// showed. One read for the whole page, so a name given here is there too.

const useKept = live(fetchPartsFn, 300_000)

let last: { of: KeptParts | null; parts: Parts } | null = null
function over(of: KeptParts | null): Parts {
  if (last === null || last.of !== of)
    last = { of, parts: partsOver(of, (route) => client.picture(route)) }
  return last.parts
}

/** `known` once the server answered or could not: before it, what a person chose is not told yet. */
export function useParts(): Parts & { known: boolean } {
  const { value, failed } = useKept()
  return { ...over(value), known: value !== null || failed }
}

/** After a change. */
export const readPartsAgain = useKept.again
