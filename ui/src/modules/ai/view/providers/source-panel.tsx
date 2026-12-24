import { useEffect, useState } from 'react'
import { Ago } from '../../../../components/ago'
import { useCut } from '../../../../components/cut'
import { PANEL_TITLE, SidePanel } from '../../../../components/parts/panel'
import { Out, TextField } from '../../../../components/settings/parts'
import { ERROR_NOTE, Pending } from '../../../../components/settings/shared'
import {
  AskDialog,
  DialogCancel,
  DialogFoot,
  PanelFacts,
} from '../../../../components/settings/side-panel'
import { TokenButton } from '../../../../components/settings/token-form'
import { MONO } from '../../../../components/tokens'
import { Button } from '../../../../components/ui/button'
import { Switch } from '../../../../components/ui/switch'
import { useAction } from '../../../../components/use-action'
import { Dot } from '../../../../components/viz'
import type { Source, SourceModel } from '../../../../lib/providers/sources'
import { useShown } from '../../../../lib/shown'
import {
  changeSourceFn,
  fetchSourceModels,
  removeSourceFn,
  replaceSourceKeyFn,
  switchSourceFn,
  trySourceFn,
} from '../../../../server/sources'
import { CallerFace, callerName } from '../callers'
import { type Choice, ModelChoice } from './model-choice'
import { SourceMark } from './source-mark'
import { choices, chosenNow, costOf, infoOf, lostBy, modelsOf, stateOf } from './sources'

// One source outside the house: how it is, its models, its key and who uses it, and what can be done
// with it.

const keyError = (v: string) => (/\s/.test(v.trim()) ? 'A key has no spaces or line breaks.' : null)

export function SourcePanel({
  source: s,
  onClose,
  onStep,
  onChanged,
}: {
  source: Source
  onClose: () => void
  onStep?: ((by: 1 | -1) => void) | undefined
  /** Something was asked of it: read the list again. */
  onChanged: () => Promise<void>
}) {
  const [asking, setAsking] = useState<'off' | 'remove' | 'models' | null>(null)
  const trying = useAction()
  const act = useAction()
  // What a try said is of what it was before the next press.
  const ask = (what: typeof asking) => {
    trying.clear()
    setAsking(what)
  }
  const info = infoOf(s.kind)
  const state = stateOf(s)
  const cost = costOf(s, callerName)
  const [on, show] = useShown(s.on, act.busy, act.error !== null)
  const quiet = { invalidate: false, onDone: onChanged }
  const turn = (to: boolean) => {
    trying.clear()
    show(to)
    act.run(() => switchSourceFn({ data: { id: s.id, on: to } }), quiet)
  }
  return (
    <SidePanel
      over="Outside the house"
      face={<SourceMark kind={s.kind} tile className="size-11" />}
      title={s.name}
      state={
        <span className="inline-flex items-center gap-2">
          <Dot state={state.dot} />
          {state.says}
        </span>
      }
      beside={
        !s.leaving && (
          <Switch
            aria-label={s.on ? `Turn ${s.name} off` : `Turn ${s.name} on`}
            checked={on}
            disabled={act.busy}
            onCheckedChange={(to) => (to || cost === null ? turn(to) : ask('off'))}
          />
        )
      }
      onClose={onClose}
      onStep={onStep}
      actions={
        s.leaving ? undefined : (
          <>
            <Button variant="outline" disabled={act.busy} onClick={() => ask('models')}>
              Change
            </Button>
            <TokenButton
              opener="Replace the key"
              title={`New key for ${s.name}`}
              label="Key"
              shapeError={keyError}
              apply={async (key) => {
                const r = await replaceSourceKeyFn({ data: { id: s.id, key } })
                if (r.ok) await onChanged()
                return r
              }}
              said={() => 'It works, and is the one used from now on.'}
            >
              {info.keys !== null && (
                <>
                  Make one at <Out href={info.keys.href}>{info.keys.at}</Out>.{' '}
                </>
              )}
              It is tried first. The old one stays until the new one works.
            </TokenButton>
            {s.on && (
              <Button
                variant="outline"
                disabled={trying.busy || act.busy}
                onClick={() =>
                  trying.run(() => trySourceFn({ data: { id: s.id } }), {
                    invalidate: false,
                    notice: (r) => `${r.value.model} answered.`,
                  })
                }
              >
                {trying.busy ? 'Trying it' : 'Try it'}
              </Button>
            )}
            <Button variant="destructive" disabled={act.busy} onClick={() => ask('remove')}>
              {act.busy && act.what === 'remove' ? 'Removing' : 'Remove'}
            </Button>
          </>
        )
      }
    >
      {[s.problem, act.error, trying.error]
        .filter((e) => e !== null)
        .map((e) => (
          <p key={e} role="alert" className={ERROR_NOTE}>
            {e}
          </p>
        ))}
      {trying.notice !== null && (
        <p role="status" className="m-0 flex items-center gap-2 text-foreground text-ui">
          <Dot state="ok" />
          {trying.notice}
        </p>
      )}
      <PanelFacts
        rows={[
          ...(s.base === null ? [] : [{ k: 'Address', v: <span className={MONO}>{s.base}</span> }]),
          { k: 'Models', v: modelsOf(s) },
          ...(s.every
            ? [{ k: 'Asked for as', v: <span className={MONO}>{`${s.id}/…`}</span> }]
            : []),
          {
            k: 'Key',
            v:
              s.keyedAt === null ? (
                'Added in LiteLLM'
              ) : (
                <>
                  Given <Ago at={s.keyedAt} />
                </>
              ),
          },
        ]}
      />
      {s.chosen.length > 0 && <Chosen source={s} />}
      <Users source={s} />
      {asking === 'models' && (
        <ChangeDialog source={s} onClose={() => ask(null)} onChanged={onChanged} />
      )}
      {(asking === 'off' || asking === 'remove') && (
        <AskDialog
          title={asking === 'off' ? `Turn ${s.name} off?` : `Remove ${s.name}?`}
          detail={[
            cost,
            asking === 'off'
              ? 'Its key is kept for when it is turned on again.'
              : 'Its key goes too.',
          ]
            .filter((x) => x !== null)
            .join(' ')}
          onClose={() => ask(null)}
        >
          <DialogFoot>
            <DialogCancel />
            <Button
              variant="destructive"
              disabled={act.busy}
              onClick={() => {
                if (asking === 'off') turn(false)
                else
                  act.run(() => removeSourceFn({ data: { id: s.id } }), {
                    ...quiet,
                    what: 'remove',
                  })
                ask(null)
              }}
            >
              {asking === 'off' ? 'Turn off' : 'Remove'}
            </Button>
          </DialogFoot>
        </AskDialog>
      )}
    </SidePanel>
  )
}

/** The ones that are named one by one, by what an app asks for. */
function Chosen({ source: s }: { source: Source }) {
  const { shown, more } = useCut(s.chosen, 6)
  return (
    <section>
      <h3 className={PANEL_TITLE}>{s.every ? 'Also called' : 'Its models here'}</h3>
      <ul className="m-0 mt-1 list-none p-0">
        {shown.map((c) => (
          <li
            key={c.name}
            className={`${MONO} flex min-h-9 items-center border-border border-t py-1.5 text-foreground first:border-t-0`}
          >
            {c.name}
          </li>
        ))}
      </ul>
      {more}
    </section>
  )
}

function Users({ source: s }: { source: Source }) {
  return (
    <section>
      <h3 className={PANEL_TITLE}>Who uses it</h3>
      {s.users === null || s.users.length === 0 ? (
        <p className="m-0 mt-1.5 text-muted-foreground text-ui">
          {s.users === null ? 'LiteLLM did not say.' : 'No app asks for its models yet.'}
        </p>
      ) : (
        <ul className="m-0 mt-1 list-none p-0">
          {s.users.map((u) => (
            <li
              key={u.key}
              className="flex min-h-12 items-start gap-3 border-border border-t py-2.5 first:border-t-0"
            >
              <CallerFace name={u.key} />
              <span className="min-w-0 flex-1 leading-[1.4]">
                <b className="block font-semibold text-foreground text-ui">{callerName(u.key)}</b>
                {u.models.map((m) => (
                  <span
                    key={m}
                    className="block text-muted-foreground text-note [overflow-wrap:anywhere]"
                  >
                    {m.startsWith(`${s.id}/`) ? m.slice(s.id.length + 1) : m}
                  </span>
                ))}
              </span>
            </li>
          ))}
        </ul>
      )}
    </section>
  )
}

/** Its name and which of its models. */
function ChangeDialog({
  source: s,
  onClose,
  onChanged,
}: {
  source: Source
  onClose: () => void
  onChanged: () => Promise<void>
}) {
  const [name, setName] = useState(s.name)
  const [choice, setChoice] = useState<Choice>({
    every: s.every,
    chosen: chosenNow(s),
  })
  const [models, setModels] = useState<SourceModel[] | 'none' | null>(null)
  const { run, busy, error } = useAction()
  useEffect(() => {
    const stop = new AbortController()
    fetchSourceModels({ data: { id: s.id }, signal: stop.signal }).then(setModels, () => {
      if (!stop.signal.aborted) setModels('none')
    })
    return () => stop.abort()
  }, [s.id])
  const listed = models === null || models === 'none' ? [] : models
  return (
    <AskDialog title={`Change ${s.name}`} onClose={onClose}>
      <form
        className="flex min-w-0 flex-col gap-4"
        onSubmit={(e) => {
          e.preventDefault()
          const { every, chosen } = choice
          run(
            () =>
              changeSourceFn({
                data: { id: s.id, name, every, chosen: every ? [] : [...chosen] },
              }),
            {
              invalidate: false,
              onDone: async () => {
                await onChanged()
                onClose()
              },
            },
          )
        }}
      >
        <TextField label="Name" autoComplete="off" maxLength={40} value={name} onValue={setName} />
        {models === null ? (
          <div className="grid min-h-9 items-center">
            <Pending />
          </div>
        ) : (
          <ModelChoice
            kind={s.kind}
            models={choices(listed, s.chosen)}
            value={choice}
            onValue={setChoice}
          />
        )}
        {models === 'none' && (
          <p className={ERROR_NOTE}>Its list of models could not be read now.</p>
        )}
        {lostBy(s, choice).map((u) => (
          <p key={u.key} className="m-0 text-note text-warning-ink [overflow-wrap:anywhere]">
            {`${callerName(u.key)} uses ${u.models.join(' and ')}, and will get no answer.`}
          </p>
        ))}
        {error !== null && (
          <p role="alert" className={ERROR_NOTE}>
            {error}
          </p>
        )}
        <DialogFoot>
          <DialogCancel />
          <Button
            type="submit"
            disabled={busy || name.trim() === '' || (!choice.every && choice.chosen.size === 0)}
          >
            {busy ? 'Saving' : 'Save'}
          </Button>
        </DialogFoot>
      </form>
    </AskDialog>
  )
}
