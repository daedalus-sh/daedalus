import { FilePenLine, LinkIcon, ScrollText } from 'lucide-react'
import { type ReactNode, useState } from 'react'
import type { VersionGap } from '../../lib/dashboard/github'
import { dated } from '../../lib/home'
import { type LogSource, logSearch } from '../../lib/log-source'
import { Face, Row } from '../home/rows'
import { IconTile } from '../icon-tile'
import { OutIcon } from '../out-icon'
import { PageAction, type PartGroup, PartRows } from './host'
import { SidePanel } from './panel'

// What a service's head, its release notes and its log are on a page that ends in "Parts and logs":
// a row each, with all of it one press away.

/** A log: its row leads to the log itself, on the page made for reading one. */
export function LogPart({
  source,
  name,
  what,
  main,
}: {
  source: LogSource
  name: string
  what: ReactNode
  /** The page's own log, not one standing beside it. */
  main?: boolean
}) {
  return (
    <PartRows of={main === true ? 'logs' : 'beside'}>
      <Row
        to={{ to: '/logs', search: logSearch(source) }}
        face={<Face icon={ScrollText} />}
        name={name}
        what={what}
      />
    </PartRows>
  )
}

/** A row that opens its rest beside the page. */
export function PanelPart({
  of,
  face,
  name,
  what,
  value,
  state,
  actions,
  children,
}: {
  of: PartGroup
  face: ReactNode
  name: string
  what: ReactNode
  value?: ReactNode
  /** The line under the panel's title. */
  state?: ReactNode
  actions?: ReactNode
  children: ReactNode
}) {
  const [open, setOpen] = useState(false)
  return (
    <>
      <PartRows of={of}>
        <Row onClick={() => setOpen(!open)} face={face} name={name} what={what} value={value} />
      </PartRows>
      {open && (
        <SidePanel
          title={name}
          face={face}
          state={state}
          actions={actions}
          onClose={() => setOpen(false)}
        >
          {children}
        </SidePanel>
      )}
    </>
  )
}

/** One service the page is about: its mark, what it is, the version. */
export function ServicePart({
  logo,
  name,
  version,
  verdict,
  what,
  actions,
  children,
}: {
  logo: string
  name: string
  version: string | null
  /** Beside the version, only when there is something to say. */
  verdict?: ReactNode
  what: ReactNode
  actions?: ReactNode
  children: ReactNode
}) {
  return (
    <>
      <PanelPart
        of="service"
        face={<IconTile src={logo} />}
        name={name}
        what={what}
        value={
          <>
            {verdict}
            {version !== null && (
              <span className="max-w-48 truncate max-rail:max-w-28">{version}</span>
            )}
          </>
        }
        state={version === null ? 'It did not say its version.' : `Version ${version}`}
        actions={actions}
      >
        {children}
      </PanelPart>
      {actions !== undefined && <PageAction>{actions}</PageAction>}
    </>
  )
}

/** The notes of what a service is on and of what it could move to. */
export function ChangesPart({
  title,
  behind,
  gap,
  children,
}: {
  title?: string
  behind: number
  gap: VersionGap | null
  children: ReactNode
}) {
  const newest = gap?.releases.at(0)
  const what =
    behind === 0
      ? 'What this version brought'
      : gap === null
        ? `${String(behind)} ${behind === 1 ? 'change' : 'changes'} since this was built`
        : `${String(behind)} newer ${behind === 1 ? 'version' : 'versions'}`
  return (
    <PanelPart
      of="changed"
      face={<Face icon={FilePenLine} />}
      name={title ?? 'What changed'}
      what={what}
      value={newest === undefined ? undefined : dated(newest.date)}
      state={what}
    >
      {children}
    </PanelPart>
  )
}

/** Pages of the service's own, each one press away. */
export function LinksPart({ links }: { links: { label: string; href: string }[] }) {
  return (
    <PanelPart
      of="more"
      face={<Face icon={LinkIcon} />}
      name="Its own pages"
      what={links.map((l) => l.label).join(', ')}
    >
      <ul className="m-0 flex list-none flex-col p-0">
        {links.map((l) => (
          <li key={l.href} className="border-border border-b last:border-b-0">
            <a
              href={l.href}
              target="_blank"
              rel="noreferrer"
              className="flex min-h-11 items-center gap-3 font-medium text-foreground text-ui hover:underline"
            >
              {l.label}
              <OutIcon className="ml-auto" />
            </a>
          </li>
        ))}
      </ul>
    </PanelPart>
  )
}
