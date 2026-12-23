import { num } from '../../../lib/format'
import type { Placement } from '../../../lib/operation-types'
import { forgetIntegrationFn } from '../../../server/modules'
import { useAction } from '../../use-action'
import { Costly, Group, Setting, Wrong } from '../kit'

// What the server holds of each game. Turning one off keeps it, so those that are off are here too;
// only this deletes it.

type Kept = Placement['kept'][number]

function HistoryRow({ kept }: { kept: Kept }) {
  const { run, busy, error } = useAction()
  const what = kept.rows === 0 ? 'Nothing kept' : `${num(kept.rows)} records`
  if (kept.rows === 0) return <Setting name={kept.name} what={what} />
  return (
    <>
      <Costly
        name={kept.name}
        what={what}
        label="Delete"
        cost={`Everything kept of ${kept.name} is deleted for good.`}
        busy={busy}
        danger
        onConfirm={() => run(() => forgetIntegrationFn({ data: { id: kept.id } }))}
      />
      {error !== null && <Wrong>{error}</Wrong>}
    </>
  )
}

export function Histories({ kept }: { kept: Kept[] }) {
  if (kept.length === 0) return null
  return (
    <Group
      title="Kept from your games"
      place="devices/roles#Kept from your games"
      note="Turning a game off keeps its history. While it is on, a computer sends its newest recordings again."
    >
      {kept.map((k) => (
        <HistoryRow key={k.id} kept={k} />
      ))}
    </Group>
  )
}
