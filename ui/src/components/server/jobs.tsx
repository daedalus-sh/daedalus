import type { NavigateOptions } from '@tanstack/react-router'
import { Database, DoorOpen, Hammer, KeyRound, type LucideIcon, Settings } from 'lucide-react'
import type { Job } from '../../host/controller/generated'
import { Face, Row, Rows } from '../home/rows'

// The jobs a computer can do for every other. Today one computer holds them all.

const JOBS: Record<
  Exclude<Job, 'unknown'>,
  { icon: LucideIcon; name: string; what: string; to: NavigateOptions }
> = {
  settings: {
    icon: Settings,
    name: 'Settings',
    what: 'Keeps what you choose, and tells the others',
    to: { to: '/settings', search: { tab: 'general' } },
  },
  'sign-in': {
    icon: KeyRound,
    name: 'Sign-in',
    what: 'Checks who a person is',
    to: { to: '/settings', search: { tab: 'people' } },
  },
  database: {
    icon: Database,
    name: 'Database',
    what: 'Keeps what your apps write down',
    to: { to: '/c/$category', params: { category: 'database' }, search: { tab: 'postgres' } },
  },
  door: {
    icon: DoorOpen,
    name: 'Door',
    what: 'Every address of your apps opens here',
    to: { to: '/c/$category', params: { category: 'network' }, search: { tab: 'general' } },
  },
  builds: {
    icon: Hammer,
    name: 'Builds',
    what: 'Makes new versions of your own apps',
    to: { to: '/computers/home/$page', params: { page: 'builds' } },
  },
}

export function Jobs({ holds }: { holds: readonly Job[] }) {
  return (
    <Rows label="What it keeps for the others">
      {holds.map((job) => {
        if (job === 'unknown') return null
        const { icon, name, what, to } = JOBS[job]
        return <Row tight key={job} to={to} face={<Face icon={icon} />} name={name} what={what} />
      })}
    </Rows>
  )
}
