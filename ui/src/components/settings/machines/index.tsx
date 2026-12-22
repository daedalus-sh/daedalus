import { useRouter, useSearch } from '@tanstack/react-router'
import type { MachinesData } from '../../../lib/dashboard/machines'
import { fetchMachinesFn } from '../../../server/nodes'
import { Ago } from '../../ago'
import { usePoll } from '../../poll'
import { BoxProvider, GatewaySync } from '../provider-models'
import { ASIDE, Band, Mono, NOTE_SHOWN, SECTIONS, Section } from '../shared'
import { ApplyEverywhere } from './agent-release'
import { Install } from './install'
import { BACK } from './machine-cells'
import { MachineRow, MachinesHead, PendingRow } from './machine-section'
import { Phones } from './phones'
import { RotateKey, RotationState } from './rotate'
import { SessionHost, SessionHostRestart } from './session-host'

// Settings › Machines — the other computers that run the agent: what each
// one is, whether the box trusts it, and what the box asks of it. One card
// per machine, and the whole story on it: the decision about a machine and
// the policy sent to it are read together, so they sit together. Phones
// and tablets are a section of their own (./phones.tsx).
//
// Every machine keeps one link to the controller — the agent on this box —
// and the page reads them all from it (lib/dashboard/machines.ts). A key
// that connected and waits has a card with the six digits the machine shows
// too, compared before approving. An approved machine's card carries
// its policy; a machine that is not connected shows what the box last knew.
//
// The second kind of setting on this page: Postgres, not site/. A decision
// or a policy reaches the controller as the desired set the moment it is
// saved, and a connected machine hears it at once — so each row saves on
// click, like Appearance, with no Apply bar. The policy rows appear only
// once a machine is approved: the box sends no policy to a key it has not.
//
// This file is the tab: the machine table (./machine-section.tsx, its cells ./machine-cells.tsx); the trust buttons are
// ./decision.tsx, letting a waiting one in ./approve.tsx, the policy rows ./policy.tsx over ./use-policy-editor.ts (the agent release row and "apply to every machine" ./agent-release.tsx),
// the install lines ./install.tsx, the phones ./phones.tsx with a new one's code and approval ./add-phone.tsx, the controller's key rotation ./rotate.tsx, the
// session host's line ./session-host.tsx.

/** A run's target as the page names it: the machine's name, the box, or its id. */
function nameOf(d: MachinesData, target: string): string {
  if (target === 'box') return 'this box'
  const m = d.machines.find((x) => (x.node?.id ?? x.pending?.id) === target)
  return m?.node?.name ?? m?.pending?.hostname ?? target
}

/** Who waits, and who is linked: what moves while a computer joins. */
const standing = (d: MachinesData) =>
  JSON.stringify(
    d.machines.map((m) => [
      m.node?.id ?? m.pending?.id,
      m.node?.state,
      m.node?.connected,
      m.pending?.pairing_code,
    ]),
  )

export function Machines({ d }: { d: MachinesData }) {
  // A machine's own "santree on the box" opens this page at
  // `?tab=machines&node=<id>&santree=on` (agent settings.rs `confirm_url`).
  const search = useSearch({ from: '/settings' })
  const router = useRouter()
  // A computer that joins shows up by itself, and its card follows it: the
  // page is loaded again only when that moved, so an open editor is left be.
  usePoll(
    async () => {
      const next = await fetchMachinesFn().catch(() => null)
      if (next !== null && standing(next) !== standing(d)) await router.invalidate()
    },
    4000,
    true,
  )
  const c = d.controller
  const sync = d.sync
  const waiting = d.machines.filter((m) => m.node === null).length
  // Phones have their own section: this table is the computers.
  const rows = d.machines.filter((m) => m.node?.light !== true)
  const phones = d.machines.filter((m) => m.node?.light === true)
  const count = rows.length
  return (
    <div className={SECTIONS}>
      <Section
        title="Machines"
        description="The other computers that run the agent: what each one is, whether the box trusts it, and what it asks of them. Open one for its whole story."
        aside={
          count === 0 ? undefined : (
            <>
              {String(count)} machine{count === 1 ? '' : 's'}
              {waiting > 0 && ` · ${String(waiting)} waiting`}
            </>
          )
        }
        body={
          count === 0 ? (
            <Band>
              <p className={NOTE_SHOWN}>
                {d.listError !== null
                  ? `The controller's list could not be read: ${d.listError}`
                  : 'No machine has joined yet. Install the agent on a machine with a line below and it appears here, waiting for you to approve it.'}
              </p>
            </Band>
          ) : (
            <>
              <ul className="m-0 list-none p-0">
                <MachinesHead />
                {rows.map((m) =>
                  m.node === null ? (
                    <PendingRow
                      key={m.pending?.id ?? ''}
                      m={m}
                      controllerFingerprint={c.reachable ? c.fingerprint : null}
                    />
                  ) : (
                    <MachineRow
                      key={m.node.id}
                      m={m}
                      lanDomain={d.lanDomain}
                      open={search.node === m.node.id || count === 1}
                      askSantree={search.santree === 'on' && search.node === m.node.id}
                    />
                  ),
                )}
              </ul>
              <ApplyEverywhere machines={d.machines} />
            </>
          )
        }
      />

      <Phones rows={phones} lanDomain={d.lanDomain} openId={search.node} />

      {d.unknownRuns.length > 0 && (
        <Section
          title="Changes without an answer"
          description="Sent to a machine that never answered, with nothing to show whether they ran. They are never sent again: look at the machine, and re-issue one from its card if it is needed."
          rows={d.unknownRuns.map((r) => ({
            k: r.operation,
            v: (
              <span className="inline-flex flex-col items-start gap-1">
                <span className="text-[0.78rem]">
                  {nameOf(d, r.target)}: may or may not have run: re-issue if needed
                </span>
                <span className={ASIDE}>
                  by {r.by}
                  {r.since !== '' && (
                    <>
                      {' · sent '}
                      <Ago at={r.since} />
                    </>
                  )}
                </span>
              </span>
            ),
          }))}
        />
      )}

      <Section
        title="The controller"
        description="The agent on this box: every machine keeps one link to it, and this page reads them all through it."
        rows={
          c.reachable
            ? [
                {
                  k: 'Machines dial',
                  v:
                    c.address === null ? (
                      <span className={ASIDE}>no listener</span>
                    ) : (
                      <Mono>{c.address}</Mono>
                    ),
                },
                { k: 'Its key', v: <Mono>{c.fingerprint}</Mono> },
                ...(c.rotation !== null
                  ? [{ k: 'Rotating', v: <RotationState r={c.rotation} /> }]
                  : []),
                { k: 'Agent', v: <Mono>{c.version}</Mono> },
                ...(d.sessionHost !== null
                  ? [{ k: 'Session host', v: <SessionHost line={d.sessionHost} /> }]
                  : []),
                {
                  k: 'Decisions',
                  v:
                    sync === null ? (
                      <span className={ASIDE}>not sent since this process started</span>
                    ) : sync.error !== null ? (
                      <span className="inline-flex flex-col items-start gap-1">
                        <span className="text-[0.78rem] text-destructive">
                          not delivered <Ago at={sync.at} />: {sync.error}
                        </span>
                        <span className={ASIDE}>{BACK}</span>
                      </span>
                    ) : (
                      <span className={ASIDE}>
                        {String(sync.sent.length)} key{sync.sent.length === 1 ? '' : 's'} handed
                        over <Ago at={sync.at} />
                        {sync.skipped.length > 0 && ` · ${String(sync.skipped.length)} left out`}
                      </span>
                    ),
                },
              ]
            : [
                {
                  k: 'State',
                  v: (
                    <span className="inline-flex flex-col items-start gap-1">
                      <span className="text-[0.78rem] text-destructive">
                        not reachable: {c.error}
                      </span>
                      <span className={ASIDE}>{BACK}</span>
                    </span>
                  ),
                },
              ]
        }
      >
        {c.reachable && (
          <div className="flex flex-wrap items-start gap-2">
            <RotateKey rotating={c.rotation !== null} />
            {d.sessionHost !== null && <SessionHostRestart line={d.sessionHost} />}
          </div>
        )}
      </Section>

      <Section
        title="The gateway"
        description="What every provider above offers becomes a route in LiteLLM, kept in step by the box."
        rows={[
          { k: 'This box', v: <BoxProvider /> },
          { k: 'Sync', v: <GatewaySync /> },
        ]}
      />

      <Section
        title="How a machine joins"
        description="One line per system, carrying this box's controller and the key to pin."
        body={<Install controller={c} />}
      />
    </div>
  )
}
