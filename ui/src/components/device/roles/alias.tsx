import { useState } from 'react'
import type { ModuleSwitch } from '../../../lib/module-switch'
import {
  type AliasState,
  aliasState,
  assignable,
  awayWords,
  computersOf,
  sameTarget,
  servingOffer,
  whyNot,
  withComputer,
} from '../../../lib/modules/features'
import type { AliasView, Placement, Target } from '../../../lib/operation-types'
import { withdrawPlacementFn } from '../../../server/placement'
import { Ago } from '../../ago'
import { useEsc } from '../../esc'
import { Button } from '../../ui/button'
import { useAction } from '../../use-action'
import type { DotState } from '../../viz'
import { Code, type LineRow, Lines, Wrong } from '../kit'
import { State } from '../overview'
import { Computers, Last, Switches, useAssign } from './answers'

// One model's name: the computers that may answer for it, and what else could. It is given to a
// computer only from here.

function targetWords(t: Target, names: Map<string, string>): string {
  if (t.machine === 'outside') return `${t.model === '*' ? 'Any model' : t.model}, from outside`
  return `${t.model} on ${t.machine === 'box' ? 'your home' : (names.get(t.machine) ?? t.machine)}`
}

const STATE: Record<AliasState, { dot: DotState; words: string }> = {
  serving: { dot: 'ok', words: 'Answers' },
  moving: { dot: 'warn', words: 'Moving' },
  unavailable: { dot: 'off', words: 'Its computer is away' },
  conflict: { dot: 'warn', words: 'Two offer it: choose one' },
  unassigned: { dot: 'off', words: 'Nobody answers' },
  'pending-apply': { dot: 'warn', words: 'After Apply' },
  'no-gateway': { dot: 'off', words: 'LiteLLM is off' },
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
  const give = useAssign(view)
  const [open, setOpen] = useState(false)
  const [asked, setAsked] = useState<Target | 'withdraw' | null>(null)
  // One step back at a time: the question first, then the row.
  useEsc(open, () => (asked === null ? setOpen(false) : setAsked(null)))
  const outside = view.active?.target?.machine === 'outside'
  const told = aliasState(view, placement.gateway, switches)
  // What is served from outside waits for no computer.
  const state = told === 'unavailable' && outside ? 'serving' : told
  const serving = servingOffer(view)
  const by = view.chosen ?? view.active?.target ?? null
  const choices = assignable(view)
  // Given to computers, and this home chooses among them for every request.
  const several = placement.gateway.chooses && view.computers.length > 0
  const listed = several
    ? view.offers.filter((o) => !view.computers.some((c) => sameTarget(c, o)))
    : view.offers
  const holds = view.offers.some((o) => o.offer && o.offered)
  const rows: LineRow[] = [
    {
      k: 'Given to',
      v:
        view.binding === null
          ? 'Nobody yet'
          : view.binding.machine === null
            ? 'Taken back'
            : targetWords({ ...view.binding, machine: view.binding.machine }, names),
      ...(view.pending ? { sub: 'Waits for LiteLLM.' } : {}),
    },
    {
      k: 'Requests go to',
      v:
        view.active === null ? (
          'Nowhere'
        ) : view.active.target === null ? (
          <Code>{view.active.upstream}</Code>
        ) : (
          targetWords(view.active.target, names)
        ),
    },
    {
      k: 'Last heard',
      v:
        serving === null || serving.reportedAt === null ? (
          serving?.machine === 'box' ? (
            'It is your home'
          ) : (
            'Never'
          )
        ) : (
          <>
            <Ago at={serving.reportedAt} />
            {!serving.reachable && ', does not answer'}
          </>
        ),
    },
    ...(view.conflict === null ? [] : [{ k: 'Why nobody answers', v: view.conflict }]),
  ]
  return (
    <li className="border-border border-t py-3.5 first:border-t-0">
      <div className="flex flex-wrap items-center gap-x-6 gap-y-2">
        <div className="min-w-0 flex-1 max-rail:basis-full">
          <p className="m-0 break-all text-body font-semibold">{view.alias}</p>
          <p className="m-0 text-ui text-muted-foreground">
            {several
              ? view.computers.map((c) => targetWords(c, names)).join(', or ')
              : by === null
                ? `${String(view.offers.length)} model${view.offers.length === 1 ? '' : 's'} could answer`
                : targetWords(by, names)}
          </p>
        </div>
        <span className="text-body text-muted-foreground max-rail:flex-1">
          <State dot={STATE[state].dot}>
            {state === 'unavailable' ? awayWords(view) : STATE[state].words}
          </State>
        </span>
        <Button
          size="sm"
          variant="outline"
          className="min-w-[4.75rem]"
          aria-expanded={open}
          onClick={() => {
            setOpen(!open)
            setAsked(null)
          }}
        >
          {open ? 'Close' : 'Change'}
        </Button>
      </div>
      {open && (
        <div className="mt-3 rounded-xl bg-raised px-4 py-1.5">
          {several ? (
            <Computers view={view} words={(t) => targetWords(t, names)} />
          ) : (
            <Lines rows={rows} />
          )}
          <ul className="m-0 list-none border-border border-t p-0 empty:hidden">
            {listed.map((o) => {
              const why = whyNot(o)
              const can = choices.some(
                (c) => c.machine === o.machine && c.kind === o.kind && c.model === o.model,
              )
              return (
                <li
                  key={`${o.machine}/${o.kind}/${o.model}`}
                  className="flex min-h-11 flex-wrap items-center gap-x-3 gap-y-1 border-border border-t py-2 text-body first:border-t-0"
                >
                  <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">
                    {targetWords(o, names)}
                    <span className="block text-ui text-muted-foreground">
                      {[why, o.reachable ? null : 'does not answer now']
                        .filter((x) => x !== null)
                        .join(', ')}
                    </span>
                  </span>
                  {can && several && asked === null && (
                    <Button
                      size="sm"
                      variant="outline"
                      disabled={give.busy}
                      onClick={() =>
                        give.assign({
                          computers: withComputer(computersOf(view), {
                            machine: o.machine,
                            kind: o.kind,
                            model: o.model,
                          }),
                        })
                      }
                    >
                      {view.computers.some((c) => c.machine === o.machine && c.kind === o.kind)
                        ? 'Use this model'
                        : 'Add'}
                    </Button>
                  )}
                  {can && !several && asked === null && (
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => setAsked({ machine: o.machine, kind: o.kind, model: o.model })}
                    >
                      Use this…
                    </Button>
                  )}
                </li>
              )
            })}
          </ul>
          {several && (
            <>
              <Switches view={view} outside={placement.outside} />
              <Last view={view} />
              {view.pending && <Lines rows={rows.slice(0, 1)} />}
              {view.conflict !== null && <Lines rows={rows.slice(-1)} />}
            </>
          )}
          {asked === null && !several && !holds && choices.length === 0 && (
            <p className="m-0 border-border border-t py-2.5 text-ui text-muted-foreground">
              {outside
                ? 'It is served from outside, so there is no computer to choose.'
                : 'No other computer offers it now, so there is nothing to choose.'}
            </p>
          )}
          {asked === null && (several || holds) && (
            <div className="pt-1 pb-2.5">
              <Button size="sm" variant="outline" onClick={() => setAsked('withdraw')}>
                Stop answering…
              </Button>
            </div>
          )}
          {asked !== null && (
            <div className="flex flex-col gap-3 pt-2 pb-2.5 text-body">
              <span>
                {asked === 'withdraw'
                  ? `Nobody answers for ${view.alias} until you give it to a computer again.`
                  : `${view.alias} is answered by ${targetWords(asked, names)}, and by no other${placement.gateway.chooses ? ' until you add one' : ''}.`}
              </span>
              <div className="flex gap-2">
                <Button
                  size="sm"
                  disabled={busy || give.busy}
                  onClick={() => {
                    const done = () => setAsked(null)
                    if (asked !== 'withdraw') {
                      give.assign({ computers: [asked] }, done)
                      return
                    }
                    const data = { alias: view.alias, revision: view.revision }
                    run(() => withdrawPlacementFn({ data }), { onDone: done })
                  }}
                >
                  {asked === 'withdraw'
                    ? busy
                      ? 'Stopping'
                      : 'Stop answering'
                    : give.busy
                      ? 'Moving it'
                      : 'Use this'}
                </Button>
                <Button size="sm" variant="outline" disabled={busy} onClick={() => setAsked(null)}>
                  Cancel
                </Button>
              </div>
            </div>
          )}
          {(error ?? give.error) !== null && <Wrong>{error ?? give.error}</Wrong>}
        </div>
      )}
    </li>
  )
}
