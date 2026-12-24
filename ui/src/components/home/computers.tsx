import { Monitor, Server } from 'lucide-react'
import { useEffect, useState } from 'react'
import type { ComputerVerdict, Status } from '../../host/controller/generated'
import { known } from '../../lib/known'
import { PLACES } from '../../lib/places'
import { fetchMachineNodesFn } from '../../server/machines'
import { DEVICE_ICON, rootOf } from '../shell/open'
import { useModules } from '../tab-status'
import { Dot, type DotState, Section } from '../viz'
import { AllLink, Face, Row, Rows } from './rows'

const DOT: Record<Status, DotState> = {
  down: 'bad',
  attention: 'warn',
  working: 'run',
  off: 'off',
  fine: 'ok',
}

/** Which kind each is, for its icon; without it they are all a computer. */
function useSystems(): ReadonlyMap<string, string> {
  const [os, setOs] = useState<ReadonlyMap<string, string>>(new Map())
  useEffect(() => {
    known('machines', fetchMachineNodesFn).then(
      (nodes) => setOs(new Map(nodes.map((n) => [n.id, n.os]))),
      () => undefined,
    )
  }, [])
  return os
}

/** The server and the computers. One that sleeps is fine, and says so. */
export function Computers({ computers }: { computers: readonly ComputerVerdict[] }) {
  const modules = useModules()
  const os = useSystems()
  const server = PLACES.find((p) => p.id === 'server')
  return (
    <Section
      title="Computers"
      place="home#Computers"
      aside={<AllLink to={{ to: '/devices' }}>All devices</AllLink>}
    >
      <Rows label="Computers">
        {server !== undefined && (
          <Row
            to={rootOf(server, modules).to}
            face={<Face icon={Server} />}
            name="Server"
            what="Load, storage, network and logs"
          />
        )}
        {computers.map((c) => (
          <Row
            key={c.id}
            to={{ to: '/devices/$id', params: { id: c.id } }}
            face={<Face icon={DEVICE_ICON[os.get(c.id) ?? ''] ?? Monitor} />}
            name={c.name}
            what={c.says.replace(/\.$/, '')}
            value={<Dot state={c.status === 'fine' && c.since !== null ? 'off' : DOT[c.status]} />}
          />
        ))}
      </Rows>
    </Section>
  )
}
