import type { PlacedApp } from '../../host/controller/generated'
import { Choices } from '../placed/choices'
import { says } from '../placed/says'
import { Details, Nothing, Wrong } from './kit'
import { State } from './overview'

/** An app you put on this computer that does not run there now: how it stands, and what to do. */
export function PlacedHere({ p, onChanged }: { p: PlacedApp; onChanged: () => unknown }) {
  const { dot, words, sub } = says(p)
  return (
    <Details
      title={p.name}
      place="device/work#App"
      note="App"
      aside={<State dot={dot}>{words}</State>}
    >
      {sub !== null && (p.now === 'refused' ? <Wrong>{sub}</Wrong> : <Nothing>{sub}</Nothing>)}
      <Choices p={p} onChanged={onChanged} />
    </Details>
  )
}
