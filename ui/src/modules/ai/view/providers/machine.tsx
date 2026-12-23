// One machine in full: its head, its actions, its models and what it offers.

import { HeadStrip, OS_MARK } from '../../../../components/machine-head'
import { BOX_MARK } from '../../../../components/machine-picker'
import { OutIcon } from '../../../../components/out-icon'
import { CAPTION, MONO } from '../../../../components/tokens'
import { Button } from '../../../../components/ui/button'
import { BoardGrid } from '../../../../components/viz'
import { cn } from '../../../../lib/cn'
import type { ProviderMachine } from '../../data/providers'
import { LifecycleBoard } from './lifecycle'
import { ModelsBoard } from './models'

/* ── one machine ──────────────────────────────────────────────────────── */

/** Where a kind documents itself. Nothing here is about a particular machine. */
const KIND_LINKS: Partial<Record<ProviderMachine['kind'], { label: string; href: string }[]>> = {
  lemonade: [
    { label: 'API docs', href: 'https://lemonade-server.ai/docs/api/lemonade/' },
    { label: 'Model library', href: 'https://lemonade-server.ai/docs/server/server_models/' },
    { label: 'GitHub', href: 'https://github.com/lemonade-sdk/lemonade' },
  ],
}

/* Under the head, hanging past the artwork so it lines up with the name —
   the same row a service page's LinkRow draws. */
const DOCS =
  '-mt-2 mb-6 ml-12 flex flex-wrap items-center gap-x-4 gap-y-1 text-note max-[44rem]:ml-0'
const DOC_LINK =
  'text-muted-foreground no-underline transition-colors hover:text-foreground hover:no-underline'

/**
 * The provider's own window, on the right of the head where every service
 * page keeps its open button.
 *
 * It goes to the provider's published hostname (`m.ui`, behind the sign-in
 * gate), drawn only while it answers. Everything the page does to a model it
 * does through a server function (server/providers.ts says why), so this link
 * is for the things the page deliberately does not do — registering a
 * checkpoint, installing a backend, deleting weights.
 */
function OpenProvider({ m }: { m: ProviderMachine }) {
  const open = m.reachable ? m.ui : null
  if (open === null) return null
  return (
    <Button asChild size="sm" variant="outline" className="mt-1.5 flex-none">
      <a href={open} target="_blank" rel="noreferrer">
        Open {m.kindName} <OutIcon />
      </a>
    </Button>
  )
}

/** Where the provider's kind is documented. */
function DocLinks({ m }: { m: ProviderMachine }) {
  const docs = KIND_LINKS[m.kind] ?? []
  if (docs.length === 0) return <div className="mb-2" />
  return (
    <p className={DOCS}>
      {docs.map((l) => (
        <a key={l.href} className={DOC_LINK} href={l.href} target="_blank" rel="noreferrer">
          {l.label} <OutIcon />
        </a>
      ))}
    </p>
  )
}

// The model server's log is not drawn here: a module that ships it brings that
// panel as its own page on this tab (`ProvidersData['logs']`, `useActiveMachine`).
export function MachineView({ m }: { m: ProviderMachine }) {
  return (
    <>
      <div className="flex items-start gap-4 max-[44rem]:flex-wrap">
        <div className="min-w-0 flex-auto">
          <MachineHead m={m} />
        </div>
        <OpenProvider m={m} />
      </div>
      <DocLinks m={m} />

      <BoardGrid>
        {/* Lemonade on a machine: install, update, power. The box's own subgen
            is a container a rebuild manages. */}
        {m.machine !== 'box' && m.kind === 'lemonade' && <LifecycleBoard m={m} />}

        {/* Only for a machine that has an agent to wait on. This box has
            none, and its provider runs on the CPU. One muted line rather than a
            board of blurred sample figures: it is a promise, not a reading. */}
        {m.machine !== 'box' && (
          <p className={cn(CAPTION, 'col-span-12 -mt-1')}>
            GPU right now — load, memory, die temperature and clock — waits on the agent's GPU live
            figures.
          </p>
        )}

        <ModelsBoard m={m} />
      </BoardGrid>
    </>
  )
}

/**
 * How a machine's provider stands, for its head chip and its picker dot.
 *
 * A machine nothing offers and no agent has seen is not a fault: it is a
 * provider not installed yet, and the head's line says what installing it does.
 */
export function standingOf(m: ProviderMachine): {
  label: string
  tone: 'ok' | 'muted' | 'bad'
  absent: boolean
} {
  const absent =
    m.reported && !m.reachable && !m.offered && m.presence === null && m.machine !== 'box'
  if (m.reachable) return { label: 'answering', tone: 'ok', absent }
  if (!m.reported) return { label: 'no report yet', tone: 'muted', absent }
  if (absent) return { label: 'not installed', tone: 'muted', absent }
  return { label: 'not answering', tone: 'bad', absent }
}

/** The strip above the boards: the machine, its provider and how it stands. */
function MachineHead({ m }: { m: ProviderMachine }) {
  const { absent, ...chip } = standingOf(m)
  // The version is said once on this page: in the Lemonade board's Version row
  // when there is one, here when there is not (this box's own provider).
  const board = m.machine !== 'box' && m.kind === 'lemonade'
  const presence =
    m.presence === null
      ? m.machine === 'box'
        ? 'a service of the tv stack'
        : m.reported
          ? 'the agent finds none'
          : 'the gateway keeps the routes it has'
      : m.presence.running
        ? 'the agent sees it running'
        : 'the agent sees it installed but not running'
  return (
    <HeadStrip
      mark={m.machine === 'box' ? BOX_MARK : OS_MARK[m.os]}
      name={m.name}
      chip={chip}
      aside={`${m.kindName}${board || m.version === null ? '' : ` ${m.version}`}`}
      line={
        <>
          <span className={MONO}>{m.base}</span> · {presence} ·{' '}
          {m.offered ? 'offered to the gateway' : 'not offered to the gateway'}
          {m.error !== null && !absent && ` · ${m.error}`}
          {absent &&
            ` · install ${m.kindName}${m.os === 'macos' ? ' for macOS (Metal)' : ''} on it and offer it on Devices › Add and manage`}
        </>
      }
    />
  )
}
