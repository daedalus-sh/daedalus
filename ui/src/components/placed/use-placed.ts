import { useCallback, useEffect, useState } from 'react'
import type { PlacedApp } from '../../host/controller/generated'
import { fetchPlacedAppsFn } from '../../server/placing'
import { usePoll } from '../poll'
import { moving } from './says'

/** Every app a person put on another computer; none until they are read, or where nobody can say. */
export function usePlaced(active = true): { placed: PlacedApp[]; load: () => Promise<void> } {
  const [placed, setPlaced] = useState<PlacedApp[]>([])
  const load = useCallback(
    () =>
      fetchPlacedAppsFn().then(setPlaced, () => {
        // What was read last still stands.
      }),
    [],
  )
  useEffect(() => {
    if (active) void load()
  }, [active, load])
  usePoll(load, placed.some(moving) ? 2_000 : 15_000, active)
  return { placed, load }
}
