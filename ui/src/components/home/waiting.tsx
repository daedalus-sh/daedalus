import { Link } from '@tanstack/react-router'
import {
  ArrowDownToLine,
  KeyRound,
  ListChecks,
  type LucideIcon,
  Monitor,
  RotateCw,
  SlidersHorizontal,
  XIcon,
} from 'lucide-react'
import { Dialog } from 'radix-ui'
import { useState } from 'react'
import type { Waiting, WaitingKind } from '../../host/controller/generated'
import { dayOf, waitingAbout } from '../../lib/home'
import { showChanges } from '../change-lines'
import { useNow } from '../poll'
import { useModules } from '../tab-status'
import { DIALOG_OVERLAY, DIALOG_PANEL } from '../tokens'
import { Button } from '../ui/button'
import { Facts } from '../viz'
import { Face, Row, Rows } from './rows'

const ICON: Record<WaitingKind, LucideIcon> = {
  restart: RotateCw,
  computer: Monitor,
  updates: ArrowDownToLine,
  changes: SlidersHorizontal,
  ends: KeyRound,
  setup: ListChecks,
}

/** What waits for the owner. A row opens a panel about itself; saved changes open their bar. */
export function WaitingRows({ things }: { things: readonly Waiting[] }) {
  const now = useNow(false) ?? Date.now()
  const [open, setOpen] = useState<Waiting | null>(null)
  return (
    <>
      <Rows label="Waiting for you">
        {things.map((w) => (
          <Row
            key={`${w.kind} ${w.name} ${w.id ?? ''}`}
            face={<Face owner={w.kind === 'updates' ? null : w.owner} icon={ICON[w.kind]} />}
            name={w.name}
            what={w.says}
            value={w.endsAt !== null ? dayOf(w.endsAt, now) : (w.count ?? undefined)}
            onClick={() => {
              if (w.kind === 'changes') showChanges()
              else setOpen(w)
            }}
          />
        ))}
      </Rows>
      <Dialog.Root
        open={open !== null}
        onOpenChange={(o) => {
          if (!o) setOpen(null)
        }}
      >
        <Dialog.Portal>
          <Dialog.Overlay className={DIALOG_OVERLAY} />
          {open !== null && <About w={open} now={now} />}
        </Dialog.Portal>
      </Dialog.Root>
    </>
  )
}

function About({ w, now }: { w: Waiting; now: number }) {
  const modules = useModules()
  const about = waitingAbout(w, modules)
  return (
    <Dialog.Content className={DIALOG_PANEL}>
      <div className="flex items-start gap-3.5">
        <Face owner={w.kind === 'updates' ? null : w.owner} icon={ICON[w.kind]} size={40} />
        <div className="min-w-0 flex-1">
          <Dialog.Title className="m-0 font-bold text-foreground text-state [overflow-wrap:anywhere]">
            {w.name}
          </Dialog.Title>
          <p className="m-0 text-muted-foreground text-ui">{w.says}</p>
        </div>
        <Dialog.Close asChild>
          <Button type="button" variant="ghost" size="icon-sm" aria-label="Close">
            <XIcon />
          </Button>
        </Dialog.Close>
      </div>
      <Dialog.Description className="mt-4 mb-0 text-body text-foreground">
        {about.is}
      </Dialog.Description>
      {w.stops !== null && <p className="mt-2 mb-0 text-body text-muted-foreground">{w.stops}</p>}
      {w.endsAt !== null && (
        <div className="mt-4">
          <Facts list rows={[{ k: 'Ends', v: dayOf(w.endsAt, now) }]} />
        </div>
      )}
      {w.names.length > 0 && (
        <ul className="mt-4 mb-0 max-h-[40vh] list-none overflow-auto p-0 text-ui">
          {w.names.map((n) => (
            <li key={n} className="border-border border-t py-2 first:border-t-0">
              {n}
            </li>
          ))}
        </ul>
      )}
      {about.to !== null && (
        <div className="mt-5 flex justify-end">
          <Button asChild className="max-rail:w-full">
            <Link {...about.to}>{about.act}</Link>
          </Button>
        </div>
      )}
    </Dialog.Content>
  )
}
