import { useState } from 'react'
import type { NetworkDraft, NetworkEdit, NetworkEffective } from '../../lib/operation-types'
import { saveNetworkEditFn } from '../../server/connectivity'
import { CELL_QUIET } from '../table'
import { Button } from '../ui/button'
import { Input } from '../ui/input'
import { useAction } from '../use-action'
import { Chip } from '../viz'
import { Mono, NOTE, SECTIONS, Section } from './shared'

// Server › Network › Addresses › Outbound (wave 6.6.5): exits, their tenants and the
// forward proxies, with what a move would restart. Each choice goes into the
// site draft and reaches site/network.json with the next Apply
// (core/site/network-edit.ts). Inbound and the section switch are
// ./network-routes.tsx.

export const ROW =
  'flex flex-wrap items-center gap-x-3 gap-y-1 border-hairline border-b py-3 last:border-b-0'

const SOURCE: Record<string, string> = {
  module: 'its default',
  site: 'site.json',
  network: 'network.json',
  run: 'this run',
  app: 'its app',
}
export const sourceOf = (s: string) => SOURCE[s] ?? s

/** A run's exit, a proxy choice or an app's exit as the draft holds it. */
const pick = (o: Record<string, unknown>, key: string, id: string): unknown => {
  const s = o[key]
  return typeof s === 'object' && s !== null ? (s as Record<string, unknown>)[id] : undefined
}
const exitIn = (v: unknown): string | null =>
  typeof v === 'object' && v !== null && typeof (v as { exit?: unknown }).exit === 'string'
    ? (v as { exit: string }).exit
    : null

function Edit({
  edit,
  label,
  variant = 'outline',
}: {
  edit: NetworkEdit
  label: string
  variant?: 'outline' | 'ghost'
}) {
  const { run, busy, error } = useAction()
  return (
    <>
      <Button
        size="sm"
        variant={variant}
        disabled={busy}
        onClick={() => run(() => saveNetworkEditFn({ data: edit }))}
      >
        {label}
      </Button>
      {error !== null && <span className="basis-full text-ui text-danger-ink">{error}</span>}
    </>
  )
}

function AddExit() {
  const [open, setOpen] = useState(false)
  const [name, setName] = useState('')
  const [vault, setVault] = useState('')
  const [expiry, setExpiry] = useState('')
  const [reminders, setReminders] = useState('')
  const { run, busy, error } = useAction()
  if (!open) {
    return (
      <li className={ROW}>
        <Button size="sm" variant="outline" onClick={() => setOpen(true)}>
          Add an exit…
        </Button>
      </li>
    )
  }
  const dates = reminders
    .split(/[\s,]+/)
    .map((d) => d.trim())
    .filter((d) => d !== '')
  return (
    <li className={`${ROW} gap-y-2`}>
      <Input
        aria-label="Owner container"
        placeholder="owner container"
        value={name}
        onChange={(e) => setName(e.target.value)}
        className="w-44"
      />
      <Input
        aria-label="Vault module"
        placeholder="vault module"
        value={vault}
        onChange={(e) => setVault(e.target.value)}
        className="w-40"
      />
      <Input
        aria-label="Key expiry"
        placeholder="key expiry YYYY-MM-DD"
        value={expiry}
        onChange={(e) => setExpiry(e.target.value)}
        className="w-44"
      />
      <Input
        aria-label="Reminder dates"
        placeholder="reminders, before the expiry"
        value={reminders}
        onChange={(e) => setReminders(e.target.value)}
        className="w-56"
      />
      <Button
        size="sm"
        disabled={busy || name === '' || vault === '' || expiry === '' || dates.length === 0}
        onClick={() =>
          run(
            () =>
              saveNetworkEditFn({
                data: { kind: 'addExit', name, vault, keyExpiry: expiry, reminderDates: dates },
              }),
            { onDone: () => setOpen(false) },
          )
        }
      >
        Add to the draft
      </Button>
      <Button size="sm" variant="ghost" disabled={busy} onClick={() => setOpen(false)}>
        Cancel
      </Button>
      {error !== null && <span className="basis-full text-ui text-danger-ink">{error}</span>}
    </li>
  )
}

export function Outbound({ net, draft }: { net: NetworkEffective; draft: NetworkDraft }) {
  const desired = draft.desired
  const exits = [...new Set([...Object.keys(net.exits), ...Object.keys(desired.exits)])].sort()
  const runs = Object.keys(net.runs).sort()
  const proxies = Object.keys(net.proxies).sort()
  return (
    <div className={SECTIONS}>
      {(draft.changes.length > 0 || draft.blocked !== null) && (
        <p className={NOTE}>
          {draft.blocked ?? `In the draft, for the next Apply: ${draft.changes.join('; ')}.`}
        </p>
      )}
      <Section
        title="Exits"
        description="The VPNs containers leave through, and who rides each."
        body={
          <ul className="m-0 list-none p-0">
            {exits.length === 0 && <li className={ROW}>No exit on this box.</li>}
            {exits.map((id) => {
              const e = net.exits[id]
              const kept = id in desired.exits
              return (
                <li key={id} className={ROW}>
                  <Mono className="text-foreground">{id}</Mono>
                  {e === undefined && <Chip tone="warn">added after Apply</Chip>}
                  {e !== undefined && !kept && <Chip tone="warn">removed after Apply</Chip>}
                  {e?.keyExpiry != null && <Chip tone="muted">key until {e.keyExpiry}</Chip>}
                  <span className={CELL_QUIET}>
                    {e === undefined || e.tenants.length === 0 ? 'no tenant' : e.tenants.join(', ')}
                  </span>
                  {kept && (e === undefined || e.tenants.length === 0) && (
                    <span className="ml-auto">
                      <Edit
                        edit={{ kind: 'removeExit', name: id }}
                        label="Remove"
                        variant="ghost"
                      />
                    </span>
                  )}
                </li>
              )
            })}
            <AddExit />
          </ul>
        }
      >
        <p className={NOTE}>
          Each exit is one VPN config in the vault, named by the container that owns it; its module
          declares which containers may use it. Moving the owner restarts every tenant. An exit
          still carrying a container cannot be removed.
        </p>
      </Section>
      <Section
        title="What leaves through them"
        description="Each container on an exit, the exits it may move to, and what a move restarts."
        body={
          <ul className="m-0 list-none p-0">
            {runs.map((id) => {
              const r = net.runs[id]
              if (r === undefined) return null
              const drafted = pick(desired.overrides, 'runs', id)
              const pinnedHere = exitIn(drafted)
              const after = pinnedHere ?? (r.source === 'run' ? null : r.exit)
              const moved = after !== null ? after !== r.exit : r.source === 'run'
              const others = r.eligible.filter((x) => x !== (after ?? r.exit))
              return (
                <li key={id} className={ROW}>
                  <Mono className="text-foreground">{id}</Mono>
                  <Chip tone="muted">{r.exit}</Chip>
                  <span className={CELL_QUIET}>from {sourceOf(r.source)}</span>
                  {moved && (
                    <Chip tone="warn">{after === null ? 'its default' : after} after Apply</Chip>
                  )}
                  <span className={CELL_QUIET}>
                    {r.eligible.length <= 1
                      ? 'pinned'
                      : others
                          .map((x) => {
                            const also = r.restartByExit[x] ?? []
                            return also.length === 0 ? x : `${x} (restarts ${also.join(', ')})`
                          })
                          .join('; ')}
                  </span>
                  <span className="ml-auto flex flex-wrap gap-2">
                    {r.eligible.length > 1 &&
                      others.map((x) => (
                        <Edit key={x} edit={{ kind: 'run', id, exit: x }} label={`Move to ${x}`} />
                      ))}
                    {drafted !== undefined && (
                      <Edit
                        edit={{ kind: 'run', id, exit: null }}
                        label="Back to its default"
                        variant="ghost"
                      />
                    )}
                  </span>
                </li>
              )
            })}
          </ul>
        }
      />
      <Section
        title="Forward proxies"
        description="The approved forward proxy each direct client may use."
        body={
          <ul className="m-0 list-none p-0">
            {proxies.length === 0 && <li className={ROW}>No client on this box may use one.</li>}
            {proxies.map((id) => {
              const p = net.proxies[id]
              if (p === undefined) return null
              const drafted = pick(desired.overrides, 'proxies', id)
              const after = typeof drafted === 'string' ? drafted : null
              return (
                <li key={id} className={ROW}>
                  <Mono className="text-foreground">{id}</Mono>
                  <Chip tone={p.selected === null ? 'muted' : 'info'}>
                    {p.selected ?? 'direct'}
                  </Chip>
                  {after !== p.selected && <Chip tone="warn">{after ?? 'direct'} after Apply</Chip>}
                  <span className={CELL_QUIET}>approved: {p.allowed.join(', ')}</span>
                  <span className="ml-auto flex flex-wrap gap-2">
                    {p.allowed
                      .filter((x) => x !== after)
                      .map((x) => (
                        <Edit key={x} edit={{ kind: 'proxy', id, peer: x }} label={`Use ${x}`} />
                      ))}
                    {after !== null && (
                      <Edit
                        edit={{ kind: 'proxy', id, peer: null }}
                        label="Clear"
                        variant="ghost"
                      />
                    )}
                  </span>
                </li>
              )
            })}
          </ul>
        }
      >
        <p className={NOTE}>
          Each choice goes into the draft and reaches network.json with the next Apply, which
          rebuilds and restarts what it names. A container that leaves through a VPN exit takes no
          forward proxy.
        </p>
      </Section>
    </div>
  )
}
