import { Container, KeyRound } from 'lucide-react'
import { type ReactNode, useId, useState } from 'react'
import { num } from '../../lib/format'
import { dated } from '../../lib/home'
import type { NetworkDraft, NetworkEdit, NetworkEffective } from '../../lib/operation-types'
import { saveNetworkEditFn } from '../../server/connectivity'
import { useCut } from '../cut'
import { Face, Row, Rows } from '../home/rows'
import { PageState, SidePanel } from '../parts'
import { useAddress } from '../server/addresses'
import { SureButton } from '../sure-button'
import { EMPTY } from '../tokens'
import { Button } from '../ui/button'
import { Input } from '../ui/input'
import { useAction } from '../use-action'
import { startHere } from '../use-armed'
import { Dot, Section } from '../viz'

// Server › Network › Addresses › What goes out: the VPNs, who leaves through each, and who may use a
// proxy. Each choice is a draft and reaches site/network.json with the next Apply.

const SOURCE: Record<string, string> = {
  module: 'its default',
  site: 'Settings',
  network: 'Settings',
  run: 'Settings',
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
  working = 'Changing…',
  quiet,
}: {
  edit: NetworkEdit
  label: string
  /** The label while it is done. */
  working?: string
  quiet?: boolean
}) {
  const { run, busy, error } = useAction()
  return (
    <>
      <Button
        size="sm"
        variant={quiet === true ? 'ghost' : 'outline'}
        disabled={busy}
        onClick={() => run(() => saveNetworkEditFn({ data: edit }))}
      >
        {busy ? working : label}
      </Button>
      <No says={error} />
    </>
  )
}

const No = ({ says }: { says: string | null }) =>
  says === null ? null : (
    <span role="alert" className="text-danger-ink text-ui">
      {says}
    </span>
  )

/** Asks first: its key and its dates have to be given again to bring it back. */
function RemoveExit({ name }: { name: string }) {
  const { run, busy, error } = useAction()
  return (
    <>
      <SureButton
        label="Remove"
        working="Removing…"
        busy={busy}
        onSure={() => run(() => saveNetworkEditFn({ data: { kind: 'removeExit', name } }))}
      />
      <No says={error} />
    </>
  )
}

function Labelled({ label, hint, children }: { label: string; hint: string; children: ReactNode }) {
  return (
    // biome-ignore lint/a11y/noLabelWithoutControl: the field is what is passed in.
    <label className="flex flex-col gap-1.5">
      <span className="font-semibold text-ui">{label}</span>
      {children}
      <span className="text-muted-foreground text-note">{hint}</span>
    </label>
  )
}

function AddExit({ onClose }: { onClose: () => void }) {
  const [name, setName] = useState('')
  const [vault, setVault] = useState('')
  const [expiry, setExpiry] = useState('')
  const [reminders, setReminders] = useState('')
  const form = useId()
  const { run, busy, error } = useAction()
  const dates = reminders
    .split(/[\s,]+/)
    .map((d) => d.trim())
    .filter((d) => d !== '')
  const ready = !busy && name !== '' && vault !== '' && expiry !== '' && dates.length > 0
  const add = () =>
    run(
      () =>
        saveNetworkEditFn({
          data: { kind: 'addExit', name, vault, keyExpiry: expiry, reminderDates: dates },
        }),
      { onDone: onClose },
    )
  return (
    <SidePanel
      title="Add a VPN"
      state="It starts when you apply"
      onClose={onClose}
      actions={
        <>
          <Button type="submit" form={form} disabled={!ready}>
            {busy ? 'Adding…' : 'Add it'}
          </Button>
          <Button variant="outline" disabled={busy} onClick={onClose}>
            Cancel
          </Button>
        </>
      }
    >
      <form
        id={form}
        className="contents"
        onSubmit={(e) => {
          e.preventDefault()
          if (ready) add()
        }}
      >
        <Labelled
          label="Name"
          hint="The container that holds it is called this. Small letters, digits and hyphens."
        >
          <Input ref={startHere} value={name} onChange={(e) => setName(e.target.value)} />
        </Labelled>
        <Labelled
          label="Its secret"
          hint="The folder that holds its key, under site/vault/modules."
        >
          <Input value={vault} onChange={(e) => setVault(e.target.value)} />
        </Labelled>
        <Labelled label="The key ends on" hint="Your VPN provider says when.">
          <Input type="date" value={expiry} onChange={(e) => setExpiry(e.target.value)} />
        </Labelled>
        <Labelled label="Remind on" hint="One or more days before that: 2027-03-20, 2027-04-01">
          <Input value={reminders} onChange={(e) => setReminders(e.target.value)} />
        </Labelled>
        <No says={error} />
      </form>
    </SidePanel>
  )
}

export function Outbound({ net, draft }: { net: NetworkEffective; draft: NetworkDraft }) {
  const [adding, setAdding] = useState(false)
  const who = useAddress()
  const called = (id: string) => who(id).owner?.name ?? id
  const desired = draft.desired
  const exits = [...new Set([...Object.keys(net.exits), ...Object.keys(desired.exits)])].sort()
  const runs = useCut(Object.entries(net.runs).sort(), 14)
  const proxies = Object.entries(net.proxies).sort()
  return (
    <div className="flex flex-col gap-11">
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={exits.length === 0 ? 'off' : 'ok'} />
          {exits.length === 0
            ? 'No VPN for going out'
            : `${num(Object.keys(net.runs).length)} go out through ${num(exits.length)} ${exits.length === 1 ? 'VPN' : 'VPNs'}`}
        </span>
      </PageState>
      {(draft.changes.length > 0 || draft.blocked !== null) && (
        <p className="m-0 text-ui text-warning-ink">
          {draft.blocked ?? `After Apply: ${draft.changes.join('; ')}.`}
        </p>
      )}
      <Section
        title="VPNs"
        aside={
          <Button size="sm" variant="outline" onClick={() => setAdding(true)}>
            Add a VPN
          </Button>
        }
      >
        <div>
          {exits.length === 0 && <p className={EMPTY}>Nothing goes out through a VPN.</p>}
          <Rows label="VPNs">
            {exits.map((id) => {
              const e = net.exits[id]
              const kept = id in desired.exits
              const free = e === undefined || e.tenants.length === 0
              const ends = e?.keyExpiry ?? null
              return (
                <Row
                  key={id}
                  face={<Face icon={KeyRound} />}
                  name={id}
                  what={[
                    free ? 'Nobody goes out through it' : `For ${num(e.tenants.length)}`,
                    ...(ends === null ? [] : [`its key ends ${dated(ends)}`]),
                  ].join(', ')}
                  {...(free ? {} : { more: e.tenants.map(called).join(', ') })}
                  value={
                    e === undefined ? (
                      <>
                        <span className="text-warning-ink">Added after Apply</span>
                        <Edit
                          edit={{ kind: 'removeExit', name: id }}
                          label="Do not add it"
                          working="Removing…"
                          quiet
                        />
                      </>
                    ) : !kept ? (
                      <span className="text-warning-ink">Removed after Apply</span>
                    ) : free ? (
                      <RemoveExit name={id} />
                    ) : null
                  }
                />
              )
            })}
          </Rows>
          <p className="explain">
            Each VPN is one key in the vault, named after the container that holds it. What may go
            out through it is said by its module. Moving that container restarts everything in it. A
            VPN that something still uses cannot be removed.
          </p>
        </div>
      </Section>

      <Section title="What goes out through them" aside={num(Object.keys(net.runs).length)}>
        <div>
          <Rows label="What goes out through a VPN">
            {runs.shown.map(([id, r]) => {
              const drafted = pick(desired.overrides, 'runs', id)
              const pinned = exitIn(drafted)
              const after = pinned ?? (r.source === 'run' ? null : r.exit)
              const moved = after !== null ? after !== r.exit : r.source === 'run'
              const others = r.eligible.filter((x) => x !== (after ?? r.exit))
              const restarts = others
                .filter((x) => (r.restartByExit[x] ?? []).length > 0)
                .map((x) => `To ${x} also restarts ${(r.restartByExit[x] ?? []).join(', ')}`)
              const more = [
                ...(moved ? [`${after ?? 'Its default'} after Apply`] : []),
                ...restarts,
              ]
              return (
                <Row
                  key={id}
                  face={<Face owner={who(id).owner} icon={Container} />}
                  name={called(id)}
                  what={
                    r.source === 'module'
                      ? `Through ${r.exit}`
                      : `Through ${r.exit}, set in ${sourceOf(r.source)}`
                  }
                  {...(more.length === 0 ? {} : { more: more.join('. ') })}
                  value={
                    r.eligible.length <= 1 && drafted === undefined ? (
                      'Always'
                    ) : (
                      <>
                        {r.eligible.length > 1 &&
                          others.map((x) => (
                            <Edit
                              key={x}
                              edit={{ kind: 'run', id, exit: x }}
                              label={`Move to ${x}`}
                            />
                          ))}
                        {drafted !== undefined && (
                          <Edit
                            edit={{ kind: 'run', id, exit: null }}
                            label="Back to its default"
                            quiet
                          />
                        )}
                      </>
                    )
                  }
                />
              )
            })}
          </Rows>
          {runs.more}
          <p className="explain">
            Always means its module allows this one VPN and no other, so it cannot be moved here.
          </p>
        </div>
      </Section>

      <Section title="Through a proxy">
        <div>
          {proxies.length === 0 && <p className={EMPTY}>No service here may use one.</p>}
          <Rows label="Through a proxy">
            {proxies.map(([id, p]) => {
              const drafted = pick(desired.overrides, 'proxies', id)
              const after = typeof drafted === 'string' ? drafted : null
              return (
                <Row
                  key={id}
                  face={<Face owner={who(id).owner} icon={Container} />}
                  name={called(id)}
                  what={p.selected === null ? 'Goes out directly' : `Through ${p.selected}`}
                  more={
                    after !== p.selected
                      ? `${after ?? 'Directly'} after Apply`
                      : `It may use ${p.allowed.join(', ')}`
                  }
                  value={
                    <>
                      {p.allowed
                        .filter((x) => x !== after)
                        .map((x) => (
                          <Edit key={x} edit={{ kind: 'proxy', id, peer: x }} label={`Use ${x}`} />
                        ))}
                      {after !== null && (
                        <Edit edit={{ kind: 'proxy', id, peer: null }} label="Go directly" quiet />
                      )}
                    </>
                  }
                />
              )
            })}
          </Rows>
          <p className="explain">
            A choice waits for Apply, which restarts what it names. What goes out through a VPN
            takes no proxy.
          </p>
        </div>
      </Section>
      {adding && <AddExit onClose={() => setAdding(false)} />}
    </div>
  )
}
