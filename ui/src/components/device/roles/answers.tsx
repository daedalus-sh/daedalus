import { useId, useState } from 'react'
import { computersOf } from '../../../lib/modules/features'
import type { AliasView, LastAnswer, Target } from '../../../lib/operation-types'
import { assignPlacementFn } from '../../../server/placement'
import { Ago } from '../../ago'
import { Button } from '../../ui/button'
import { Input } from '../../ui/input'
import { Switch } from '../../ui/switch'
import { useAction } from '../../use-action'
import { type LineRow, Lines, Setting, Wrong } from '../kit'

// The computers that may answer for one name, its two switches, and who answered last.

const sentence = (s: string) => `${s.charAt(0).toUpperCase()}${s.slice(1)}`

type Change = { computers?: Target[]; wake?: boolean; outside?: string | null }

/** Changes one thing of a name; the rest stays as it was read. */
export function useAssign(view: AliasView) {
  const action = useAction()
  const assign = (to: Change, onDone?: () => void) =>
    action.run(
      () =>
        assignPlacementFn({
          data: {
            alias: view.alias,
            revision: view.revision,
            computers: to.computers ?? computersOf(view),
            wake: to.wake ?? view.binding?.wake ?? false,
            outside: to.outside === undefined ? (view.binding?.outside ?? null) : to.outside,
          },
        }),
      onDone === undefined ? {} : { onDone },
    )
  return { ...action, assign }
}

const ROW =
  'flex min-h-11 flex-wrap items-center gap-x-3 gap-y-1 border-border border-t py-2 text-body first:border-t-0'

export function Computers({ view, words }: { view: AliasView; words: (t: Target) => string }) {
  const { assign, busy, error } = useAssign(view)
  const all = computersOf(view)
  return (
    <>
      <ol className="m-0 list-none p-0">
        {view.computers.map((c, i) => (
          <li key={`${c.machine}/${c.kind}`} className={ROW}>
            <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">
              {words(c)}
              <span className="block text-ui text-muted-foreground">
                {c.not === null ? 'Can answer now' : sentence(c.waking ?? c.not)}
              </span>
            </span>
            {i > 0 && (
              <Button
                size="sm"
                variant="outline"
                disabled={busy}
                aria-label={`Put ${words(c)} first`}
                onClick={() => assign({ computers: [plain(c), ...all.filter((_, n) => n !== i)] })}
              >
                Put first
              </Button>
            )}
            {all.length > 1 && (
              <Button
                size="sm"
                variant="outline"
                disabled={busy}
                aria-label={`Take ${words(c)} out`}
                onClick={() => assign({ computers: all.filter((_, n) => n !== i) })}
              >
                Take out
              </Button>
            )}
          </li>
        ))}
      </ol>
      {all.length > 1 && (
        <p className="m-0 border-border border-t py-2.5 text-ui text-muted-foreground">
          The one that can answer soonest is asked. Between two alike, it is the first here.
        </p>
      )}
      {error !== null && <Wrong>{error}</Wrong>}
    </>
  )
}

const plain = ({ machine, kind, model }: Target): Target => ({ machine, kind, model })

/** What may happen when none of them can answer: nothing, unless a person turned it on. */
export function Switches({ view, outside }: { view: AliasView; outside: string[] }) {
  const wake = useAssign(view)
  const pay = useAssign(view)
  const kept = view.binding?.outside ?? null
  const [name, setName] = useState<string | null>(null)
  const list = useId()
  return (
    <div className="border-border border-t">
      <Setting
        name="Wake one of them"
        what="When none is awake, the first that sleeps is woken, and whoever asked waits for it."
        wrong={wake.error}
      >
        <Switch
          checked={view.binding?.wake === true}
          disabled={wake.busy}
          aria-label={`Wake a computer for ${view.alias}`}
          onCheckedChange={(on) => wake.assign({ wake: on })}
        />
      </Setting>
      <Setting
        name="Pay outside"
        what={
          kept === null
            ? 'When none of them can answer, the question goes to a service outside your home, which costs money.'
            : `When none of them can answer, the question goes to ${kept}, outside your home, which costs money.`
        }
        wrong={pay.error}
        below={
          name !== null && (
            <form
              className="flex flex-wrap items-center gap-2 pt-3"
              onSubmit={(e) => {
                e.preventDefault()
                if (name.trim() !== '') pay.assign({ outside: name.trim() }, () => setName(null))
              }}
            >
              <Input
                className="max-w-[22rem] flex-1"
                aria-label="The outside model"
                placeholder="Name of the outside model"
                list={list}
                value={name}
                onChange={(e) => setName(e.target.value)}
              />
              <datalist id={list}>
                {outside.map((o) => (
                  <option key={o} value={o} />
                ))}
              </datalist>
              <Button size="sm" type="submit" disabled={pay.busy || name.trim() === ''}>
                Turn on
              </Button>
              <Button size="sm" type="button" variant="outline" onClick={() => setName(null)}>
                Cancel
              </Button>
            </form>
          )
        }
      >
        <Switch
          checked={kept !== null}
          disabled={pay.busy}
          aria-label={`Pay outside for ${view.alias}`}
          onCheckedChange={(on) => {
            if (on) setName(outside.length === 1 ? (outside[0] ?? '') : '')
            else pay.assign({ outside: null }, () => setName(null))
          }}
        />
      </Setting>
    </div>
  )
}

const END: Record<LastAnswer['end'], string | null> = {
  answering: 'It is answering now.',
  whole: null,
  cut: 'It stopped half way, and whoever asked was told so.',
  left: 'Whoever asked did not wait for the end.',
  nobody: null,
}

/** The choice that was really made, and why. */
export function Last({ view }: { view: AliasView }) {
  const last = view.last
  if (last === null) return null
  const others = last.others.map((o) => `${o.name} ${o.why}.`)
  const row: LineRow = {
    k: 'Last request',
    v: (
      <>
        {last.end === 'nobody' ? 'Nobody answered' : (last.by ?? 'Outside your home')},{' '}
        <Ago at={last.at} />
      </>
    ),
    sub: [last.why, ...(last.end === 'nobody' ? [] : others), END[last.end]]
      .filter((s) => s !== null && s !== '')
      .join(' '),
  }
  return (
    <div className="border-border border-t">
      <Lines rows={[row]} />
    </div>
  )
}
