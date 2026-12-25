import { useSearch } from '@tanstack/react-router'
import { useEffect, useState } from 'react'
import { TWO } from '../../../../components/figure'
import { AllLink } from '../../../../components/home/rows'
import { type MachineItem, MachineSwitcher } from '../../../../components/machine-picker'
import { PageState, PageStateSoon } from '../../../../components/parts'
import { MadeOf } from '../../../../components/server/made-of'
import { page } from '../../../../components/server/overview'
import { useGateway, useSources } from '../../../../components/server/reads'
import { useWait } from '../../../../components/together'
import { Dot, Section } from '../../../../components/viz'
import { duration, num } from '../../../../lib/format'
import { homeComputer } from '../../../../lib/home-computer'
import { known } from '../../../../lib/known'
import { fetchMachineNodesFn } from '../../../../server/machines'
import type { ProviderMachine, ProvidersData } from '../../data/providers'
import { WhoAsks } from '../callers'
import { RequestDays, TokenDays } from '../litellm-boards'
import { answerers } from './jobs'
import { MachineView, standingOf } from './machine'
import { Picture, type Seen } from './picture'
import { AddSource } from './source-add'
import { SourcePanel } from './source-panel'
import { isSettling } from './sources'

// Server › AI: which computer answers what, how much it is asked and by whom, then the computers with
// their models. Every computer is in the one answer, so a pick only draws again; the address keeps it.

/* A dot only where a computer is not as it should be: never a row of green. */
function MachinePills({ machines, active }: { machines: ProviderMachine[]; active: string }) {
  const items: MachineItem[] = machines.map((m) => {
    const standing = standingOf(m)
    // The kind is in the name only where one computer runs two of them.
    const ambiguous = machines.filter((o) => o.machine === m.machine).length > 1
    return {
      key: m.id,
      label: m.machine === 'box' ? homeComputer() : m.name,
      os: m.machine === 'box' ? 'box' : m.os,
      selected: active === m.id,
      link: {
        to: '/c/$category',
        params: { category: 'ai' },
        search: { tab: 'providers', machine: m.id },
      },
      sub: ambiguous ? m.kindName : undefined,
      dot: standing.tone === 'ok' ? null : standing.tone,
      title: `${m.kindName}: ${standing.label}`,
    }
  })
  return <MachineSwitcher items={items} label="Computer" className="mb-5" />
}

/**
 * The machine the tab shows: the one the URL names, else the default, else the
 * first. A module page on this tab reads it too, to draw beside the same one.
 */
export function useActiveMachine(data: ProvidersData): ProviderMachine | undefined {
  const search = useSearch({ from: '/c/$category' })
  const wanted = search.machine ?? data.defaultMachine
  return data.machines.find((m) => m.id === wanted || m.machine === wanted) ?? data.machines[0]
}

const asleepFor = (s: number | null): string =>
  s === null
    ? 'Asleep'
    : s < 172_800
      ? `Asleep for ${duration(s)}`
      : `Asleep for ${num(Math.round(s / 86_400))} days`

const NOBODY: ReadonlyMap<string, Seen> = new Map()

/** Each computer's photo, and since when it sleeps. */
function useSeen(): ReadonlyMap<string, Seen> {
  const [seen, setSeen] = useState<ReadonlyMap<string, Seen> | null>(null)
  useWait(seen === null)
  useEffect(() => {
    known('machines', fetchMachineNodesFn).then(
      (nodes) =>
        setSeen(
          new Map(
            nodes.map((n) => [
              n.id,
              {
                says: asleepFor(n.lastSeenAgo),
                node: n,
              },
            ]),
          ),
        ),
      () => setSeen(new Map()),
    )
  }, [])
  return seen ?? NOBODY
}

export function ProvidersView({ data }: { data: ProvidersData }) {
  const active = useActiveMachine(data)
  const gateway = useGateway().value
  const seen = useSeen()
  const sources = useSources().value
  const [open, setOpen] = useState<string | null>(null)
  const at = sources?.findIndex((s) => s.id === open) ?? -1
  const shown = sources?.[at]
  const settling = sources?.some(isSettling) === true
  // LiteLLM follows within seconds; until it has, ask again.
  useEffect(() => {
    if (!settling) return
    const t = setInterval(() => void useSources.again(), 3_000)
    return () => clearInterval(t)
  }, [settling])
  const who = answerers(data.machines, gateway?.routing.routes ?? [], sources)
  const g = data.chain.gateway
  const known = gateway !== null || !g.configured || g.error !== null
  const asleep = who.filter((a) => a.machine !== null && !a.awake)
  const broken = who.filter((a) => a.source !== null && a.source.problem !== null)
  const failed = gateway === null ? 0 : gateway.window.failed / Math.max(gateway.window.requests, 1)

  return (
    <>
      {known ? (
        <PageState>
          <span className="inline-flex items-center gap-2">
            <Dot
              state={
                g.error !== null || broken.length > 0 ? 'bad' : asleep.length > 0 ? 'off' : 'ok'
              }
            />
            {g.error !== null
              ? 'LiteLLM does not answer'
              : !g.configured
                ? 'Nothing asks for a model here'
                : broken.length > 0
                  ? `Something is wrong with ${broken.map((a) => a.name).join(' and ')}`
                  : asleep.length > 0
                    ? `${asleep.map((a) => a.name).join(' and ')} ${asleep.length === 1 ? 'is' : 'are'} asleep`
                    : 'Every model answers'}
          </span>
        </PageState>
      ) : (
        <PageStateSoon />
      )}
      {g.error !== null && <p className="m-0 mb-6 text-danger-ink text-ui">{g.error}</p>}
      {who.length > 0 && (gateway !== null || !g.configured) && (
        <Picture
          of={who}
          seen={seen}
          open={open}
          onOpen={(id) => setOpen(open === id ? null : id)}
        />
      )}
      {sources !== null && (
        <div className="mt-6 flex justify-end @max-[42rem]/page:justify-start">
          <AddSource
            sources={sources}
            onAdded={async (id) => {
              await useSources.again()
              setOpen(id)
            }}
          />
        </div>
      )}
      {(who.length > 0 || sources !== null) && <div className="mb-11" />}
      {shown !== undefined && sources !== null && (
        <SourcePanel
          key={shown.id}
          source={shown}
          onClose={() => setOpen(null)}
          onStep={
            sources.length < 2
              ? undefined
              : (by) =>
                  setOpen(sources[(at + by + sources.length) % sources.length]?.id ?? shown.id)
          }
          onChanged={useSources.again}
        />
      )}
      {gateway?.configured === true && (
        <>
          <div className={TWO}>
            <RequestDays data={gateway}>
              {failed > 0.02 && (
                <p className="m-0 mt-2 text-muted-foreground text-ui">
                  {`${num(failed * 100)}% failed`}
                  {asleep.length > 0 && ', mostly asked of a computer that is asleep'}
                </p>
              )}
            </RequestDays>
            <TokenDays data={gateway} />
          </div>
          <WhoAsks
            data={gateway}
            most={6}
            aside={<AllLink to={page('ai', 'gateway')}>All requests</AllLink>}
          />
        </>
      )}
      {data.machines.length === 0 ? (
        <p className="m-0 text-muted-foreground text-ui">
          No computer answers for AI yet. Turn on models for one in Computers, Add and manage.
        </p>
      ) : (
        <Section id="models" title="Computers" className="mt-11">
          <MachinePills machines={data.machines} active={active?.id ?? ''} />
          {active !== undefined && <MachineView m={active} />}
        </Section>
      )}
      <MadeOf of="ai" />
    </>
  )
}
