import { TerminalIcon } from 'lucide-react'
import { useState } from 'react'
import type {
  HomeTool,
  ToolComputer,
  ToolCopy,
  ToolsPage,
  ToolUpdated,
} from '../../host/controller/generated'
import { markOf } from '../../lib/marks'
import type { ToolsChange, ToolsUpdateStatus } from '../../lib/operation-types'
import { copySays, installerOf, newerOf, type Stand, standOf, type ToolAct } from '../../lib/tools'
import { changeToolsFn, fetchToolsUpdateStatus, updateToolCopyFn } from '../../server/tools'
import { Code, Nothing, Wrong } from '../device/kit'
import { IconTile } from '../icon-tile'
import { OutIcon } from '../out-icon'
import { usePolledStatus } from '../status'
import { SureButton } from '../sure-button'
import { Button } from '../ui/button'
import { Steps, Wrote } from '../updates/run'
import { useAction } from '../use-action'
import { Dot } from '../viz'
import { useTools } from './read'

// The home's tools: one list, the same version on every computer. A tool that was there already is
// shown as it is, and Daedalus keeps it only when a person hands it over.

export type ToolsLoaded = { page: ToolsPage; status: ToolsUpdateStatus }

const PHASES = [
  'validating',
  'waiting',
  'resolving',
  'writing',
  'committing',
  'building',
  'switching',
  'verifying',
  'pushing',
]

type Ask = (change: ToolsChange) => void

export function Tools({ d }: { d: ToolsLoaded }) {
  const page = useTools().value ?? d.page
  // The end of a change is told where it was asked for; an old one is not told again.
  const [here, setHere] = useState(false)
  const { status, running, refusal, start } = usePolledStatus({
    initial: d.status,
    fetch: () => fetchToolsUpdateStatus(),
    onSettle: () => void useTools.again(),
  })
  const ask: Ask = (change) => {
    setHere(true)
    window.scrollTo({ top: 0 })
    start(async () => {
      const r = await changeToolsFn({ data: change })
      return r.ok ? { ok: true, value: r.id } : { ok: false, reason: r.reason }
    })
  }
  const behind = page.tools.flatMap((t) => {
    const to = newerOf(t, page.newest)
    return to === null ? [] : [[t.id, to] as const]
  })
  return (
    <div className="flex flex-col gap-11">
      {page.problem !== null && (
        <Wrong>The list does not read, so nothing changes: {page.problem}</Wrong>
      )}
      {(running || here) && <Change status={status} running={running} refusal={refusal} />}
      {behind.length > 1 && (
        <div>
          <Button
            disabled={running}
            onClick={() => ask({ do: 'update', tools: Object.fromEntries(behind) })}
          >
            Update all {behind.length} everywhere
          </Button>
        </div>
      )}
      {page.tools.map((t) => (
        <Tool key={t.id} t={t} page={page} busy={running} ask={ask} />
      ))}
    </div>
  )
}

/** The change that goes on, or how the one asked for here ended. */
function Change({
  status,
  running,
  refusal,
}: {
  status: ToolsUpdateStatus
  running: boolean
  refusal: string | null
}) {
  if (refusal !== null)
    return (
      <p role="alert" className="m-0 text-body text-danger-ink">
        {refusal}
      </p>
    )
  const s =
    running && status.state !== 'running' ? { ...status, state: 'running', phase: '' } : status
  if (s.state === 'idle') return null
  const failed = s.state === 'failed'
  return (
    <section aria-live="polite" className="flex flex-col gap-3">
      <h2 className="m-0 text-section [overflow-wrap:anywhere]">
        {running
          ? s.phase === '' || s.what === ''
            ? 'Starting'
            : s.what
          : failed
            ? 'Nothing changed'
            : 'Done'}
      </h2>
      <p className="m-0 text-body text-muted-foreground">
        {running
          ? 'You can leave this page. What runs now keeps its version until it starts again.'
          : failed
            ? 'Every computer keeps the version it had.'
            : s.phase === 'no-change'
              ? 'The list said so already.'
              : 'The other computers follow by themselves; one that is away, when it is back.'}
      </p>
      {(running || failed) && <Steps status={s} only={PHASES} />}
      {!running && <Wrote status={s} />}
    </section>
  )
}

function Tool({ t, page, busy, ask }: { t: HomeTool; page: ToolsPage; busy: boolean; ask: Ask }) {
  const icon = markOf(t.id)
  const to = newerOf(t, page.newest)
  const newest = page.newest[t.id] ?? null
  return (
    <section data-place={`computers/tools#${t.id}`} className="min-w-0 scroll-mt-6">
      <header className="flex flex-wrap items-center gap-x-3.5 gap-y-3 pb-3">
        {icon === null ? (
          <span className="grid size-9 flex-none place-items-center rounded-[23%] bg-raised">
            <TerminalIcon aria-hidden="true" className="size-5" strokeWidth={1.75} />
          </span>
        ) : (
          <IconTile src={icon} size={36} />
        )}
        <div className="min-w-0 flex-[1_1_14rem]">
          <h2 className="m-0 text-section">{t.name}</h2>
          <p className="m-0 text-ui text-muted-foreground tabular-nums">
            {t.version === null
              ? `On no computer from here${newest === null ? '' : `. The newest is ${newest}`}`
              : to !== null
                ? `${t.version}, and ${to} is out`
                : newest === null
                  ? `${t.version}. Its maker did not answer now`
                  : `${t.version}, the newest`}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button asChild size="sm" variant="ghost">
            <a href={t.notes} target="_blank" rel="noreferrer">
              What is new <OutIcon />
            </a>
          </Button>
          {t.before !== null && (
            <SureButton
              label={`Back to ${t.before}`}
              working="Going back"
              ask="On every computer?"
              disabled={busy}
              onSure={() => ask({ do: 'back', tool: t.id })}
            />
          )}
          {to !== null && (
            <Button
              size="sm"
              disabled={busy}
              onClick={() => ask({ do: 'update', tools: { [t.id]: to } })}
            >
              Update everywhere
            </Button>
          )}
        </div>
      </header>
      <ul className="m-0 list-none border-border border-t p-0">
        {page.computers.map((c) => (
          <Computer key={c.id} t={t} c={c} newest={newest} busy={busy} ask={ask} />
        ))}
      </ul>
    </section>
  )
}

const LABEL: Record<Exclude<ToolAct, 'remove'>, string> = {
  install: 'Install',
  'take-over': 'Let Daedalus keep it',
}

function Computer({
  t,
  c,
  newest,
  busy,
  ask,
}: {
  t: HomeTool
  c: ToolComputer
  newest: string | null
  busy: boolean
  ask: Ask
}) {
  const s: Stand = standOf(t, c)
  const act = (a: ToolAct) => {
    if (a === 'remove') return ask({ do: 'remove', tool: t.id, computer: c.id })
    ask({
      do: 'add',
      tool: t.id,
      computer: c.id,
      mode: a,
      ...(t.version === null && newest !== null ? { version: newest } : {}),
    })
  }
  return (
    <li className="border-border border-b py-3 last:border-b-0">
      <div className="flex flex-wrap items-center gap-x-6 gap-y-2">
        <div className="min-w-0 flex-[1_1_16rem]">
          <p className="m-0 flex items-baseline gap-2.5 text-body">
            <Dot state={s.dot} />
            <b className="font-semibold">{c.name}</b>
            {s.version !== null && (
              <span className="text-muted-foreground tabular-nums">{s.version}</span>
            )}
          </p>
          {s.says !== '' && (
            <p
              className={`m-0 pl-[18px] text-ui [overflow-wrap:anywhere] ${s.wrong ? 'text-danger-ink' : 'text-muted-foreground'}`}
            >
              {s.says}
            </p>
          )}
        </div>
        <div className="flex flex-none flex-wrap items-center gap-2 text-ui">
          {s.acts.map((a) =>
            a === 'remove' ? (
              <SureButton
                key={a}
                label="Stop keeping it"
                working="Asking"
                ask="It goes from there, and what was there before comes back."
                disabled={busy}
                onSure={() => act(a)}
              />
            ) : (
              <Button
                key={a}
                size="sm"
                variant="outline"
                // Nothing to put there: the list has no version, and the maker named none.
                disabled={busy || (t.version === null && newest === null)}
                onClick={() => act(a)}
              >
                {LABEL[a]}
              </Button>
            ),
          )}
        </div>
      </div>
      {s.copies.map((copy) => (
        <Copy
          key={copy.path}
          t={t}
          c={c}
          copy={copy}
          kept={s.version !== null}
          did={
            c.report?.updates.filter((u) => u.tool === t.id && u.path === copy.path).at(-1) ?? null
          }
        />
      ))}
    </li>
  )
}

/** A copy Daedalus did not put there: where it is, who brought it, and its own update. */
function Copy({
  t,
  c,
  copy,
  kept,
  did,
}: {
  t: HomeTool
  c: ToolComputer
  copy: ToolCopy
  /** Daedalus keeps one beside it. */
  kept: boolean
  did: ToolUpdated | null
}) {
  const { run, busy, error } = useAction()
  const [asked, setAsked] = useState<string | null>(null)
  const ended = did !== null && did.request === asked ? did : null
  const waits = asked !== null && ended === null
  const says =
    error ??
    (ended === null
      ? waits
        ? `${installerOf(copy.how)} was asked.`
        : null
      : !ended.ok
        ? `It did not update: ${ended.said}`
        : ended.from === ended.to
          ? 'That is its newest already.'
          : `Updated from ${ended.from ?? 'before'} to ${ended.to ?? 'a newer one'}.`)
  const bad = error !== null || ended?.ok === false
  return (
    <div className="mt-2 flex flex-wrap items-center gap-x-6 gap-y-1 pl-[18px]">
      <div className="min-w-0 flex-[1_1_16rem] text-ui text-muted-foreground">
        <p className="m-0 tabular-nums">
          {kept && 'Also there: '}
          {copy.version ?? 'A copy that does not say its version'}. {copySays(copy)}
          {copy.picked && ' Picked by hand.'}
        </p>
        <Code>{copy.path}</Code>
        {says !== null && (
          <p role="status" className={bad ? 'm-0 text-danger-ink' : 'm-0 text-foreground'}>
            {says}
          </p>
        )}
      </div>
      {copy.update && c.state === 'here' && (
        <Button
          size="sm"
          variant="outline"
          disabled={busy || waits}
          onClick={() =>
            run(async () => {
              const r = await updateToolCopyFn({
                data: { computer: c.id, tool: t.id, path: copy.path },
              })
              if (!r.ok) throw new Error(r.reason)
              setAsked(r.id)
              return useTools.again()
            })
          }
        >
          {waits ? 'Updating' : `Update with ${installerOf(copy.how)}`}
        </Button>
      )}
    </div>
  )
}

/** While the first answer comes. */
export const ToolsWaiting = () => <Nothing>Looking at every computer.</Nothing>
