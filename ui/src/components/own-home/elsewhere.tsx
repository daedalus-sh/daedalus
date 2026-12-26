import { useCallback, useEffect, useState } from 'react'
import type { AppPlaces, OwnHome } from '../../host/controller/generated'
import { fetchAppPlacesFn } from '../../server/placing'
import { LINE } from '../device/manage/meet'
import { moving } from '../placed/says'
import { Body } from '../placed/where'
import { usePoll } from '../poll'

/** The same first apps on the other computers of a home that one computer keeps: which can have
 * one, and where each is. An app that is on this one stays here. */
export function Elsewhere({ home }: { home: OwnHome }) {
  const [all, setAll] = useState<AppPlaces[] | null>(null)
  const ids = home.apps
    .filter((a) => a.stands === 'offered')
    .map((a) => a.id)
    .join(' ')
  const load = useCallback(
    () =>
      Promise.all(
        ids.split(' ').flatMap((app) => (app === '' ? [] : [fetchAppPlacesFn({ data: { app } })])),
      ).then(
        (said) => setAll(said.filter((a) => a !== null)),
        () => {
          // What was read last still stands.
        },
      ),
    [ids],
  )
  useEffect(() => {
    void load()
  }, [load])
  const soon = all?.some((a) => a.placed !== null && moving(a.placed)) === true
  usePoll(load, soon ? 2_000 : 5_000, all !== null)
  if (all === null) return <p className={LINE}>One moment</p>
  if (all.length === 0) return <p className={LINE}>Every app is on {home.computer}.</p>
  if (all.every((a) => a.computers.length === 0 && a.placed === null))
    return <p className={LINE}>None yet. A code from above adds one, and it can run apps too.</p>
  return (
    <ul className="m-0 list-none p-0">
      {all.map((at) => (
        <li
          key={at.app}
          className="border-border border-t py-4 first:border-t-0"
          data-other={at.app}
          data-now={at.placed?.now ?? 'nowhere'}
        >
          <h3 className="m-0 mb-1.5 font-semibold text-body">{at.name}</h3>
          <Body at={at} load={load} page={false} />
        </li>
      ))}
    </ul>
  )
}
