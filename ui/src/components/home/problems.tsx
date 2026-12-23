import { Link } from '@tanstack/react-router'
import {
  BellRing,
  Clock,
  HardDrive,
  History,
  type LucideIcon,
  Monitor,
  Settings2,
  TriangleAlert,
} from 'lucide-react'
import type { Concern, Verdict } from '../../host/controller/generated'
import { concernTo } from '../../lib/home'
import { useModules } from '../tab-status'
import { BOX } from '../tokens'
import { Button } from '../ui/button'
import { Dot } from '../viz'
import { Face } from './rows'

const ICON: Record<Concern['kind'], LucideIcon> = {
  service: TriangleAlert,
  unit: Settings2,
  alert: BellRing,
  disk: HardDrive,
  backup: History,
  job: Clock,
  computer: Monitor,
}

/** What needs someone: each with why, and the one page to go to. */
export function ProblemBox({ verdict }: { verdict: Verdict }) {
  const modules = useModules()
  return (
    <ul className={`${BOX} m-0 list-none px-4.5 py-0.5`}>
      {verdict.home.concerns.map((c) => {
        const { to, label } = concernTo(c, verdict, modules)
        return (
          <li
            key={`${c.kind} ${c.name}`}
            data-problem={c.status}
            className="flex items-center gap-4 border-input border-t py-4 first:border-t-0 max-rail:flex-wrap max-rail:gap-x-3.5 max-rail:gap-y-2.5"
          >
            <Face owner={c.kind === 'disk' ? null : c.owner} icon={ICON[c.kind]} size={40} />
            <span className="min-w-0 flex-1 max-rail:basis-[60%]">
              <b className="flex items-baseline gap-2.5 font-bold text-state">
                <Dot state={c.status === 'down' ? 'bad' : 'warn'} />
                <span className="min-w-0 [overflow-wrap:anywhere]">{c.name}</span>
              </b>
              <span className="block text-muted-foreground text-ui">{c.says}</span>
            </span>
            <Button asChild variant="outline" className="max-rail:w-full">
              <Link {...to}>{label}</Link>
            </Button>
          </li>
        )
      })}
    </ul>
  )
}
