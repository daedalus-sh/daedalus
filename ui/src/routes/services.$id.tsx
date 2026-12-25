import { createFileRoute, notFound, useRouter } from '@tanstack/react-router'
import { ArrowUpRightIcon } from 'lucide-react'
import { type ReactNode, useMemo } from 'react'
import { ServiceFace } from '../components/apps/tiles'
import { BoardsPlaceholder } from '../components/category-nav'
import { GuardedAwait } from '../components/error'
import { useVerdict } from '../components/home/reads'
import { ServiceLogs } from '../components/logs'
import { ModuleBoards, type ModulePayload } from '../components/modules/boards'
import { Inside, ThingHead } from '../components/place-head'
import { Brief } from '../components/service/brief'
import { Past, Versions } from '../components/service/changed'
import { Health, MadeOf, useCopies, useRuns } from '../components/service/health'
import { Hero, States } from '../components/service/hero'
import { Picture, useScene } from '../components/service/now-picture'
import { type Part, PartOf } from '../components/service/parts'
import { ServiceForm } from '../components/service/settings'
import type { At } from '../components/shell/open'
import { Coming, Together } from '../components/together'
import { Button } from '../components/ui/button'
import type { DotState } from '../components/viz'
import type { Owner, Run } from '../host/controller/generated'
import { isServiceTab, type ServiceTab } from '../lib/app-items'
import { known } from '../lib/known'
import type { ModuleSwitch } from '../lib/module-switch'
import { moduleById } from '../lib/modules/registry'
import { servicesOf } from '../lib/places'
import { SERVICES, type Service } from '../lib/services'
import { useSettled } from '../lib/settled'
import type { UpdatesData } from '../modules/system/data/updates'
import { fetchModuleBoards, fetchModuleSwitchFn } from '../server/modules'

// The page of one service: what it is about, what changed, its health, its lines and its settings.
// Its module draws all it knows once (components/service/parts.tsx); each page here shows a part.

type Search = { tab?: ServiceTab }

export const Route = createFileRoute('/services/$id')({
  validateSearch: (s: Record<string, unknown>): Search =>
    isServiceTab(s.tab) && s.tab !== 'overview' ? { tab: s.tab } : { tab: undefined },
  loaderDeps: ({ search }) => ({ tab: search.tab ?? 'overview' }),
  loader: async ({ params, deps, parentMatchPromise }) => {
    const { loaderData } = await parentMatchPromise
    const service = servicesOf(loaderData?.modules ?? []).find((s) => s.id === params.id)
    if (service === undefined) return { off: await switchedOff(params.id) }
    const [category = '', tab = ''] = service.page.split('/')
    const [sw = null] = await known(`switch/${service.module}`, () =>
      fetchModuleSwitchFn({ data: { ids: [service.module] } }),
    )
    if (sw?.running === false) return { off: { sw, s: service } }
    return {
      off: null,
      service,
      sw,
      boards:
        deps.tab === 'settings' ? null : fetchModuleBoards({ data: { module: category, tab } }),
      updates:
        deps.tab === 'changed' || deps.tab === 'overview'
          ? fetchModuleBoards({ data: { module: 'system', tab: 'updates' } })
          : null,
    }
  },
  component: ServicePage,
  notFoundComponent: () => (
    <ThingHead at={{ kind: 'service', id: '', tab: 'overview' }} title="Not found">
      Nothing by that name runs here.
    </ThingHead>
  ),
})

/** What is switched off has no page of its own in the map; it is still something this server has. */
async function switchedOff(id: string): Promise<{ sw: ModuleSwitch; s: Service }> {
  const s = SERVICES.find((x) => x.id === id)
  const module = s?.module ?? id
  const [sw] = await known(`switch/${module}`, () =>
    fetchModuleSwitchFn({ data: { ids: [module] } }),
  )
  if (sw === undefined || sw.running) throw notFound()
  return { sw, s: s ?? { id, name: id, line: '', page: '', module } }
}

function SwitchedOff({ sw, s }: { sw: ModuleSwitch; s: Service }) {
  const router = useRouter()
  return (
    <Hero
      at={{ kind: 'service', id: s.id, tab: 'overview' }}
      face={<ServiceFace s={s} size={60} />}
      name={s.name}
      line={s.line}
      state={{
        dot: 'off',
        says: 'Off. Its data is still here, and it starts again when you switch it on.',
      }}
    >
      <ServiceForm m={sw} name={s.name} web={[]} alone onMoved={() => void router.invalidate()} />
    </Hero>
  )
}

const NONE = Promise.resolve(null)

const PART: Record<Exclude<ServiceTab, 'settings'>, Part> = {
  overview: 'own',
  changed: 'changed',
  health: 'health',
  logs: 'logs',
}

function ServicePage() {
  const d = Route.useLoaderData()
  return d.off === null ? <Shown {...d} /> : <SwitchedOff {...d.off} />
}

type Data = Extract<ReturnType<typeof Route.useLoaderData>, { off: null }>

function Shown({ service: s, sw, boards, updates }: Data) {
  const { tab = 'overview' } = Route.useSearch()
  const at: At = { kind: 'service', id: s.id, tab }
  const owner: Owner = { kind: 'module', id: s.module, name: s.name }
  const runs = useRuns()
  const copies = useCopies()
  const mine = useMemo(() => runs.value?.runs.filter((r) => isOf(r, s)) ?? null, [runs.value, s])
  const containers = s.runs ?? sw?.containers ?? []
  const web = sw === null ? [] : webOf(s, sw)
  const key = `${s.id}/${tab}`

  // Only the first page is all its module's: on the others it may have nothing to add.
  const waits = tab === 'overview' ? <Waits page={s.page} /> : null
  const own = boards !== null && tab !== 'settings' && (
    <GuardedAwait resetKey={key} slot="boards" promise={boards} fallback={waits}>
      {(payload: ModulePayload) => (
        <PartOf value={PART[tab]}>
          <ModuleBoards payload={payload} option={s.option} fallback={waits} />
        </PartOf>
      )}
    </GuardedAwait>
  )
  const state = useHow(s, sw, mine)
  const copied =
    copies.value?.services.find((c) => c.owner.kind === 'module' && c.owner.id === s.module) ?? null
  const asked = { probe: web[0]?.name ?? null, containers }
  const said = useSettled('updates', updates ?? NONE) as ModulePayload | null | undefined
  const news = (said?.data as UpdatesData | undefined) ?? null
  if (tab === 'overview')
    return (
      <ServiceHero s={s} at={at} owner={owner} sw={sw} state={state}>
        <Inside at={at} />
        <Together key={key} fallback={waits}>
          {own}
          <Brief
            key={s.id}
            s={s}
            owner={owner}
            asked={asked}
            state={state}
            runs={mine}
            copies={copied}
            web={web}
            updates={news}
          />
        </Together>
      </ServiceHero>
    )
  if (tab === 'settings')
    return (
      <>
        <ThingHead at={at} />
        <Settings s={s} sw={sw} />
      </>
    )
  if (tab === 'health')
    return (
      <>
        <ThingHead at={at} />
        <Together key={key}>
          {copies.value === null && <Coming />}
          <Health key={s.id} asked={asked} runs={mine} copies={copied}>
            {own}
          </Health>
        </Together>
      </>
    )
  if (tab === 'changed')
    return (
      <>
        <ThingHead at={at} />
        <Together key={key}>
          <div className="flex flex-col gap-11">
            {updates !== null && (
              <GuardedAwait resetKey={key} slot="versions" promise={updates} fallback={null}>
                {(p: ModulePayload) => (
                  <Versions d={p.data as unknown as UpdatesData} containers={containers} />
                )}
              </GuardedAwait>
            )}
            {/* Two parts of one service, each with its notes: a section's gap between them. */}
            <div className="empty:hidden [&>.grid+*]:mt-11">{own}</div>
            <Past owner={owner} containers={s.runs ?? null} />
          </div>
        </Together>
      </>
    )
  return (
    <>
      <ThingHead at={at} />
      <Together key={key}>
        {s.logs !== undefined && <ServiceLogs source={s.logs} title={`${s.name} logs`} />}
        {own}
        {mine === null && <Coming />}
        <OtherLogs runs={mine} />
      </Together>
    </>
  )
}

const isOf = (r: Run, s: Service): boolean =>
  r.owner?.kind === 'module' &&
  r.owner.id === s.module &&
  (s.runs === undefined || s.runs.some((c) => (r.container ?? r.id).includes(c)))

/** The addresses that are this service's own. */
const webOf = (s: Service, sw: ModuleSwitch) =>
  s.runs === undefined
    ? sw.web
    : sw.web.filter((w) => w.name === (s.web ?? s.id) || s.runs?.includes(w.name))

function Waits({ page }: { page: string }) {
  const [category = '', tab = ''] = page.split('/')
  const spec = moduleById(category)
  return spec === undefined ? null : (
    <PartOf value="all">
      <BoardsPlaceholder
        spec={{ ...spec, tabs: spec.tabs.map((t) => ({ ...t, head: false })) }}
        tab={tab}
      />
    </PartOf>
  )
}

/** The lines of what its own view does not show. */
function OtherLogs({ runs }: { runs: readonly Run[] | null }) {
  const jobs = (runs ?? []).filter((r) => r.logs !== null)
  if (jobs.length < 2) return null
  return (
    <div className="mt-11">
      <MadeOf runs={jobs} />
    </div>
  )
}

function useHow(s: Service, sw: ModuleSwitch | null, runs: readonly Run[] | null) {
  const { value } = useVerdict()
  if (sw !== null && !sw.running) return { dot: 'off' as DotState, says: 'Off' }
  const said = value?.services.find((v) => v.owner.kind === 'module' && v.owner.id === s.module)
  if (said === undefined) return value === null || value === undefined ? null : undefined
  // Its module holds others too: their trouble is not its own.
  const wrong = runs?.find(
    (r) => r.state === 'failed' || r.state === 'restarting' || r.state === 'off',
  )
  if (s.runs !== undefined && said.status !== 'fine' && wrong === undefined)
    return { dot: 'ok' as DotState, says: 'Running' }
  if (said.status === 'fine') return { dot: 'ok' as DotState, says: 'Running' }
  return { dot: (said.status === 'down' ? 'bad' : 'warn') as DotState, says: said.says }
}

function ServiceHero({
  s,
  at,
  owner,
  sw,
  state,
  children,
}: {
  s: Service
  at: At
  owner: Owner
  sw: ModuleSwitch | null
  state: ReturnType<typeof useHow>
  children: ReactNode
}) {
  const scene = useScene(s.runs === undefined || s.id === 'jellyfin' ? owner : null)
  const web = sw === null ? [] : webOf(s, sw)
  const first = web[0]
  const where = first === undefined ? null : first.public ? 'Anyone' : 'At home only'
  return (
    <Hero
      at={at}
      face={<ServiceFace s={s} size={60} />}
      opens={first !== undefined}
      name={s.name}
      line={s.line}
      state={state == null ? state : { ...state, says: <States of={[state.says, where]} /> }}
      actions={
        first !== undefined &&
        sw?.running === true && (
          <Button asChild>
            <a href={`https://${first.hostname}`} target="_blank" rel="noreferrer">
              Open <ArrowUpRightIcon />
            </a>
          </Button>
        )
      }
      {...(scene === null || scene.picture === null
        ? {}
        : {
            picture: (
              <Picture src={scene.picture} name={scene.name} says={scene.says} done={scene.done} />
            ),
          })}
    >
      {children}
    </Hero>
  )
}

function Settings({ s, sw }: { s: Service; sw: ModuleSwitch | null }) {
  const router = useRouter()
  if (sw === null)
    return (
      <p className="m-0 text-muted-foreground">
        It comes with the home computer itself, so there is nothing to set here.
      </p>
    )
  return (
    <ServiceForm
      m={sw}
      name={s.name}
      web={webOf(s, sw)}
      alone={s.runs === undefined}
      onMoved={() => void router.invalidate()}
    />
  )
}
