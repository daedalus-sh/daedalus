import { useState } from 'react'
import type { ContainerApp, Opens, PlacedApp } from '../../host/controller/generated'
import { OutIcon } from '../out-icon'
import { Choices } from '../placed/choices'
import { usePlaced } from '../placed/use-placed'
import { type Asked, AskFirst } from '../settings/ask-first'
import { Button } from '../ui/button'
import { Switch } from '../ui/switch'
import { Code, Details, type LineRow, Lines, Setting } from './kit'
import { PlacedHere } from './placed'
import { KeptData, RemoveApp } from './remove'
import type { View } from './view'

/** The apps this computer runs, each with who can open it and where; on the computer itself, also the
 * ones of the others that open here. From the home, also those a person put there. */
export function Apps({ v }: { v: View }) {
  const front = v.d.status?.front ?? null
  const containers = v.d.status?.containers ?? null
  const { here } = v
  const { placed, load } = usePlaced(here === null)
  const mine = placed.filter((p) => p.computer === v.d.node.id)
  const all = front?.apps ?? []
  const own = all.filter((a) => a.computer === null)
  const put = (id: string) => mine.find((p) => p.app === id && p.now === 'runs')
  const waiting = mine.filter((p) => put(p.app) === undefined || own.every((a) => a.id !== p.app))
  const others = here === null ? [] : all.filter((a) => a.computer !== null)
  // One with no page to open is an app all the same.
  const closed = (containers?.apps ?? []).filter((a) => !own.some((m) => m.id === a.id))
  return (
    <>
      {waiting.map((p) => (
        <PlacedHere key={p.app} p={p} onChanged={load} />
      ))}
      {own
        .filter((a) => waiting.every((p) => p.app !== a.id))
        .map((a) => (
          <App
            key={a.id}
            a={a}
            runs={containers?.apps.find((r) => r.id === a.id)}
            v={v}
            problem={here === null ? null : (front?.problem ?? null)}
            placed={put(a.id)}
            onChanged={load}
          />
        ))}
      {closed
        .filter((a) => waiting.every((p) => p.app !== a.id))
        .map((a) => (
          <Details key={a.id} title={a.name} place="device/work#App" note="App without a page">
            <Lines rows={versionOf(a)} />
            <Newer of={a} v={v} />
            {here !== null && <RemoveApp here={here} app={a} runs />}
          </Details>
        ))}
      {others.length > 0 && (
        <Details title="Apps on your other computers" place="device/work#Other apps">
          <Lines
            rows={others.map((a) => ({
              id: `${a.computer ?? ''}/${a.id}`,
              k: a.name,
              v: <Address of={a} />,
              sub: `On ${a.computer ?? ''}`,
            }))}
          />
        </Details>
      )}
      {here !== null && <KeptData here={here} kept={containers?.kept ?? []} />}
    </>
  )
}

const bare = (address: string) => address.replace(/^http:\/\//, '')

function Address({ of: { address } }: { of: Opens }) {
  if (address === null) return <>Nowhere now</>
  return (
    <a href={address} target="_blank" rel="noreferrer">
      {bare(address)} <OutIcon />
    </a>
  )
}

const versionOf = (r: ContainerApp | undefined): LineRow[] =>
  r?.version == null ? [] : [{ k: 'Version', v: r.version }]

/** The newer version that is tested: one press, on the computer itself. */
function Newer({ of, v: { d, here } }: { of: ContainerApp; v: View }) {
  const [asking, setAsking] = useState<Asked | null>(null)
  const { name, version, newer } = of
  const { doing, last } = d.status?.containers ?? {}
  const updating = doing === `Updating ${name}`
  const failed = last?.app === of.id && !last.ok && !updating ? last.said : null
  const go = () => here?.ask({ do: 'app_update', app: of.id })
  const press = () =>
    newer?.changes_data === true
      ? setAsking({
          title: `Update ${name} to ${newer.version}?`,
          detail: `The new version may change what ${name} has kept, and then the one before cannot open it any more. Daedalus makes no copy first. If the new version does not start, the one before comes back by itself.`,
          yes: 'Update',
          go,
        })
      : go()
  return (
    <>
      {newer != null && (
        <Setting
          name={
            newer.version === version
              ? 'A newer build is ready'
              : `Version ${newer.version} is ready`
          }
          what={
            updating
              ? 'Updating. It is closed until the new version answers.'
              : here === null
                ? 'It ran well in another home first. Updated in Daedalus on that computer.'
                : 'It ran well in another home first.'
          }
          {...(failed === null ? {} : { wrong: failed })}
        >
          {here !== null && (
            <Button
              size="sm"
              variant="outline"
              disabled={here.busy || !here.c.mayChange || doing != null}
              onClick={press}
            >
              Update
            </Button>
          )}
        </Setting>
      )}
      <AskFirst asked={asking} onClose={() => setAsking(null)} />
    </>
  )
}

function App({
  a,
  runs,
  v,
  problem,
  placed,
  onChanged,
}: {
  a: Opens
  runs: ContainerApp | undefined
  v: View
  problem: string | null
  /** A person put it there from the home. */
  placed: PlacedApp | undefined
  onChanged: () => unknown
}) {
  const [asking, setAsking] = useState<Asked | null>(null)
  const { here } = v
  const open = a.network === true
  const change = (on: boolean) => here?.ask({ do: 'app_network', app: a.id, on })
  return (
    <Details
      title={a.name}
      place="device/work#App"
      note="App"
      aside={
        a.address !== null && (
          <Button asChild size="sm" variant="outline">
            <a href={a.address} target="_blank" rel="noreferrer">
              Open <OutIcon />
            </a>
          </Button>
        )
      }
    >
      <Lines
        rows={[
          {
            k: 'Who can open it',
            v: open ? 'Anyone on your home network' : 'Only your computers and phones',
          },
          {
            k: 'Its address',
            v: <Address of={a} />,
            sub:
              problem ??
              'In the browser of any computer with Daedalus, at home and away. On a phone, in the Daedalus app.',
          },
          ...(open
            ? [
                {
                  k: 'On your home network',
                  v:
                    a.network_address === null ? (
                      'No network now'
                    ) : (
                      <Code copy>{bare(a.network_address)}</Code>
                    ),
                },
              ]
            : []),
          ...versionOf(runs),
        ]}
      />
      <Setting
        name="Also on my home network"
        what={
          here === null
            ? 'Changed in Daedalus on that computer.'
            : 'For a television, or anything else without Daedalus.'
        }
      >
        {here === null ? (
          <span className="text-ui text-muted-foreground">{open ? 'On' : 'Off'}</span>
        ) : (
          <Switch
            aria-label="Also on my home network"
            checked={open}
            disabled={here.busy || !here.c.mayChange}
            onCheckedChange={(on) =>
              on
                ? setAsking({
                    title: `Let anyone on your home network open ${a.name}?`,
                    detail:
                      'Everyone on your Wi-Fi can open it, guests too, without signing in to Daedalus.',
                    yes: 'Let them',
                    go: () => change(true),
                  })
                : change(false)
            }
          />
        )}
      </Setting>
      {runs !== undefined && <Newer of={runs} v={v} />}
      {placed !== undefined && <Choices p={placed} onChanged={onChanged} />}
      {here !== null && v.d.status?.containers != null && <RemoveApp here={here} app={a} runs />}
      <AskFirst asked={asking} onClose={() => setAsking(null)} />
    </Details>
  )
}
