import { fetchInventoryFn } from '../../server/machines'
import { PlacePage } from '../parts'
import { SetUp } from '../set-up'

/** What the home computer has set up, ours or not. */
export const ServerSetUp = () => (
  <PlacePage page="/computers/home/setup">
    <SetUp look={() => fetchInventoryFn({ data: { id: null } })} off="Not allowed here." />
  </PlacePage>
)
