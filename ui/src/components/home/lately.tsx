import {
  ArrowDownToLine,
  Hammer,
  type LucideIcon,
  Monitor,
  RotateCw,
  SlidersHorizontal,
  Smartphone,
} from 'lucide-react'
import type { Happened, HappenedKind } from '../../host/controller/generated'
import { happenedTo, lineOf, serviceNamed, whoSaid } from '../../lib/home'
import type { ModuleManifest } from '../../lib/modules/manifest'
import { useModules } from '../tab-status'
import { Dot } from '../viz'
import { Face, Row, Rows } from './rows'

const ICON: Record<HappenedKind, LucideIcon> = {
  update: ArrowDownToLine,
  build: Hammer,
  deploy: Hammer,
  settings: SlidersHorizontal,
  restart: RotateCw,
  computer: Monitor,
}

const iconOf = (e: Happened, name: string): LucideIcon =>
  e.kind === 'computer' && /iphone|ipad|phone/i.test(name) ? Smartphone : ICON[e.kind]

/** What happened, the newest first. `full` also says all it was about, why it failed and who asked. */
export function LatelyRows({
  events,
  when,
  full = false,
}: {
  events: readonly Happened[]
  when: (at: number) => string
  full?: boolean
}) {
  const modules = useModules()
  return (
    <Rows label="Lately">
      {events.map((e) => {
        const { name, what } = lineOf(e, modules)
        const more = full ? rest(e, modules) : ''
        return (
          <Row
            key={`${e.kind} ${String(e.at)} ${e.id ?? ''} ${name}`}
            to={happenedTo(e, modules)}
            face={<Face owner={e.about[0]?.owner ?? null} icon={iconOf(e, name)} />}
            name={name}
            what={
              e.went === 'failed' ? (
                <>
                  <Dot state="bad" className="mr-2" />
                  {what}
                </>
              ) : (
                what
              )
            }
            {...(more === '' ? {} : { more })}
            value={when(e.at)}
          />
        )
      })}
    </Rows>
  )
}

function rest(e: Happened, modules: readonly ModuleManifest[]): string {
  const many =
    e.about.length > 1
      ? e.about
          .map((a) => `${serviceNamed(a, modules)}${a.to === null ? '' : ` ${a.to}`}`)
          .join(', ')
      : ''
  const who = e.who === null ? '' : `Asked by ${whoSaid(e.who.name)}`
  return [e.why ?? '', many, who].filter(Boolean).join('. ')
}
