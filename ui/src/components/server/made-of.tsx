import { Box as FALLBACK } from 'lucide-react'
import type { LogSource } from '../../lib/log-source'
import { allPages } from '../../lib/places'
import { pinsOf } from '../../lib/updates'
import { Face, Row } from '../home/rows'
import { IconTile } from '../icon-tile'
import { LogPart, PartRows } from '../parts'
import { useModules } from '../tab-status'
import { useUpdates } from './reads'

// "Parts and logs" of the pages that read many services: the log first, then who does the work.

type Part = { id: string; name: string; what: string; page: string }
const DAEDALUS: Part = {
  id: 'daedalus',
  name: 'Daedalus',
  what: 'This interface and what runs behind it',
  page: '/server/versions',
}
const PARTS: Record<string, { log: LogSource; what: string; parts: Part[] }> = {
  server: { log: { home: true }, what: 'What everything wrote', parts: [DAEDALUS] },
  health: {
    log: { container: 'gatus' },
    what: 'What asks every address wrote',
    parts: [
      {
        id: 'gatus',
        name: 'Gatus',
        what: 'Asks every address if it answers',
        page: 'monitoring/probes',
      },
      {
        id: 'monitoring',
        name: 'Grafana',
        what: 'Watches the figures and sends the alerts',
        page: 'monitoring/alerts',
      },
      {
        id: 'prometheus',
        name: 'Prometheus',
        what: 'Keeps the figures',
        page: 'monitoring/metrics',
      },
      {
        id: 'healthchecks',
        name: 'Healthchecks',
        what: 'Waits for each job to report',
        page: 'monitoring/jobs',
      },
    ],
  },
  updates: {
    log: { unit: 'daedalus-controller.service' },
    what: 'What the updater wrote',
    parts: [
      DAEDALUS,
      { id: 'registry', name: 'Zot', what: 'Keeps the images', page: 'system/zot' },
    ],
  },
  system: { log: { home: true }, what: 'What everything wrote', parts: [DAEDALUS] },
  logs: {
    log: { container: 'loki' },
    what: 'What the log store itself wrote',
    parts: [
      { id: 'logging', name: 'Log store', what: 'Keeps every line. Loki', page: 'monitoring/logs' },
    ],
  },
  builds: {
    log: { unit: 'buildkitd.service' },
    what: 'What the builder wrote',
    parts: [
      { id: 'registry', name: 'Zot', what: 'Keeps the images', page: 'system/zot' },
      {
        id: 'verdaccio',
        name: 'Verdaccio',
        what: 'A copy of npm at home',
        page: 'system/verdaccio',
      },
    ],
  },
}

export function MadeOf({ of }: { of: keyof typeof PARTS }) {
  const modules = useModules()
  const updates = useUpdates().value
  const p = PARTS[of]
  if (p === undefined) return null
  const pages = allPages(modules)
  const pins = updates === null ? [] : pinsOf(updates)
  const version = (id: string) =>
    id === 'daedalus'
      ? updates?.engine.pinned?.rev?.slice(0, 7)
      : (
          pins.find((x) => x.row.container === id) ??
          pins.find((x) => x.key.startsWith('c:') && x.of === null && x.name.toLowerCase() === id)
        )?.from
  return (
    <>
      <LogPart main source={p.log} name="Logs" what={p.what} />
      <PartRows of="service">
        {p.parts.map((x) => (
          <Row
            key={x.id}
            to={pages.find((q) => q.key === x.page)?.to ?? null}
            face={
              x.id === 'daedalus' ? (
                <IconTile src="/icon.svg" full />
              ) : (
                <Face owner={{ kind: 'module', id: x.id, name: x.name }} icon={FALLBACK} />
              )
            }
            name={x.name}
            what={x.what}
            value={version(x.id)}
          />
        ))}
      </PartRows>
    </>
  )
}
