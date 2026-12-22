import { useState } from 'react'
import type { ModuleSwitch } from '../../lib/module-switch'
import {
  type AliasState,
  aliasState,
  assignable,
  servingOffer,
  whyNot,
} from '../../lib/modules/features'
import type { AliasView, Placement, Target } from '../../lib/operation-types'
import { assignPlacementFn, withdrawPlacementFn } from '../../server/placement'
import { Ago } from '../ago'
import { CELL_QUIET } from '../table'
import { Button } from '../ui/button'
import { useAction } from '../use-action'
import { Chip } from '../viz'
import { Mono } from './shared'

// One model alias on Settings › Features (wave 6.6.6): the machine the plan
// chooses, what the gateway routes to now, every offer with its last report,
// and the confirm that assigns or withdraws it. Nothing here moves an alias
// without that confirm.

const ROW = 'flex flex-col gap-2 border-hairline border-b px-5 py-4 last:border-b-0'

function targetWords(t: Target, names: Map<string, string>): string {
  const machine = t.machine === 'box' ? 'this box' : (names.get(t.machine) ?? t.machine)
  return `${t.model} on ${machine}`
}

const ALIAS_STATE: Record<AliasState, { tone: 'ok' | 'warn' | 'info' | 'muted'; words: string }> = {
  serving: { tone: 'ok', words: 'served' },
  moving: { tone: 'info', words: 'moving: the gateway catches up' },
  unavailable: { tone: 'warn', words: 'unavailable: its machine is not answering' },
  conflict: { tone: 'warn', words: 'two offers: choose one' },
  unassigned: { tone: 'muted', words: 'not served' },
  'pending-apply': { tone: 'info', words: 'waiting for the gateway' },
  'no-gateway': { tone: 'muted', words: 'no gateway runs' },
}

export function AliasRow({
  view,
  placement,
  switches,
  names,
}: {
  view: AliasView
  placement: Placement
  switches: ModuleSwitch[]
  names: Map<string, string>
}) {
  const { run, busy, error } = useAction()
  const [asked, setAsked] = useState<Target | 'withdraw' | null>(null)
  const state = aliasState(view, placement.gateway, switches)
  const shown = ALIAS_STATE[state]
  const serving = servingOffer(view)
  const choices = assignable(view)
  const holds = view.offers.some((o) => o.offer && o.offered)
  return (
    <li className={ROW}>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <Mono className="text-foreground">{view.alias}</Mono>
        <Chip tone={shown.tone}>{shown.words}</Chip>
        {holds && asked === null && (
          <Button
            size="sm"
            variant="ghost"
            className="ml-auto"
            onClick={() => setAsked('withdraw')}
          >
            Withdraw…
          </Button>
        )}
      </div>
      <dl className="m-0 grid grid-cols-[10rem_1fr] gap-x-3 gap-y-1 text-[0.8rem]">
        <dt className="text-muted-foreground">Assigned</dt>
        <dd className="m-0">
          {view.binding === null ? (
            <span className={CELL_QUIET}>never</span>
          ) : view.binding.machine === null ? (
            <span className={CELL_QUIET}>withdrawn</span>
          ) : (
            targetWords({ ...view.binding, machine: view.binding.machine }, names)
          )}
          {view.pending && <span className={CELL_QUIET}>, waiting for the gateway</span>}
        </dd>
        <dt className="text-muted-foreground">Chosen machine</dt>
        <dd className="m-0">
          {view.chosen === null ? (
            <span className={CELL_QUIET}>none</span>
          ) : (
            targetWords(view.chosen, names)
          )}
        </dd>
        <dt className="text-muted-foreground">Active target</dt>
        <dd className="m-0">
          {view.active === null ? (
            <span className={CELL_QUIET}>the gateway routes it nowhere</span>
          ) : view.active.target === null ? (
            <>
              the gateway’s own route to <Mono>{view.active.upstream}</Mono>
            </>
          ) : (
            targetWords(view.active.target, names)
          )}
        </dd>
        <dt className="text-muted-foreground">Last report</dt>
        <dd className="m-0">
          {serving === null || serving.reportedAt === null ? (
            <span className={CELL_QUIET}>
              {serving?.machine === 'box' ? 'this box, read at each sync' : 'none'}
            </span>
          ) : (
            <>
              <Ago at={serving.reportedAt} />
              {!serving.reachable && ', not answering'}
            </>
          )}
        </dd>
        {view.conflict !== null && (
          <>
            <dt className="text-muted-foreground">Not served</dt>
            <dd className="m-0">{view.conflict}</dd>
          </>
        )}
        {state === 'pending-apply' && (
          <>
            <dt className="text-muted-foreground">Pending</dt>
            <dd className="m-0">
              The gateway ({placement.gateway.module}) is on in the draft: Apply to serve it.
            </dd>
          </>
        )}
      </dl>
      <ul className="m-0 flex list-none flex-col gap-1 p-0 text-[0.8rem]">
        {view.offers.map((o) => {
          const why = whyNot(o)
          const can = choices.some(
            (c) => c.machine === o.machine && c.kind === o.kind && c.model === o.model,
          )
          return (
            <li key={`${o.machine}/${o.kind}/${o.model}`} className="flex flex-wrap gap-x-2">
              <span>{targetWords(o, names)}</span>
              {o.refused && <Chip tone="warn">refused by the machine</Chip>}
              {why !== null && !o.refused && <span className={CELL_QUIET}>{why}</span>}
              {!o.reachable && <span className={CELL_QUIET}>not answering</span>}
              {can && asked === null && (
                <Button
                  size="sm"
                  variant="outline"
                  className="ml-auto"
                  onClick={() => setAsked({ machine: o.machine, kind: o.kind, model: o.model })}
                >
                  Serve from here…
                </Button>
              )}
            </li>
          )
        })}
      </ul>
      {asked !== null && (
        <div className="flex flex-col gap-2 rounded-xl border border-hairline px-4 py-3 text-[0.8rem]">
          <span>
            {asked === 'withdraw'
              ? `Stop serving ${view.alias} from every machine that offers it. It stays off until you assign it again.`
              : `Serve ${view.alias} from ${targetWords(asked, names)}. Every other offer of it is switched off, and a machine that comes back later stays off.`}
          </span>
          <div className="flex gap-2">
            <Button
              size="sm"
              disabled={busy}
              onClick={() =>
                run(async () => {
                  const answer =
                    asked === 'withdraw'
                      ? await withdrawPlacementFn({
                          data: { alias: view.alias, revision: view.revision },
                        })
                      : await assignPlacementFn({
                          data: { alias: view.alias, revision: view.revision, ...asked },
                        })
                  if (answer.ok) setAsked(null)
                  return answer
                })
              }
            >
              {asked === 'withdraw' ? 'Withdraw' : 'Assign'}
            </Button>
            <Button size="sm" variant="outline" disabled={busy} onClick={() => setAsked(null)}>
              Cancel
            </Button>
          </div>
        </div>
      )}
      {error !== null && <span className="text-[0.8rem] text-danger">{error}</span>}
    </li>
  )
}
