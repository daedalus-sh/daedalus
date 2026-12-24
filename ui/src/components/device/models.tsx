import { useEffect, useState } from 'react'
import { cn } from '../../lib/cn'
import { num } from '../../lib/format'
import type { ProviderKind } from '../../lib/providers/kinds'
import { MODE_WORD, MODEL_MODES, type ModelPolicy } from '../../lib/providers/policy'
import { errorText } from '../../lib/redact'
import { useShown } from '../../lib/shown'
import {
  fetchBoxProvidersFn,
  fetchGatewaySyncFn,
  fetchProviderModelsFn,
  runGatewaySyncFn,
  saveBoxProvidersFn,
} from '../../server/nodes'
import { Ago } from '../ago'
import { ASIDE, CONTROL_H, Mono, Stack } from '../settings/shared'
import { Bar } from '../skeleton'
import { Button } from '../ui/button'
import { Input } from '../ui/input'
import { Picker } from '../ui/picker'
import { Switch } from '../ui/switch'
import { useAction } from '../use-action'
import { Setting } from './kit'

// The models a provider serves, as the operator curates them for the
// gateway: an alias, a switch, a mode — each row saved on its own, into the
// computer's settings or, for the server's own speech to text,
// the server's own. The gateway sync reads the same policy; "Sync now" runs it
// and the line under the table says what the last run did.

type Row = Awaited<ReturnType<typeof fetchProviderModelsFn>>['models'][number]
type Catalog = Awaited<ReturnType<typeof fetchProviderModelsFn>>

const MODE_OPTIONS = MODEL_MODES.map((m) => ({ value: m, label: MODE_WORD[m] }))

function ModelRow({
  m,
  busy,
  failed,
  wrong,
  onChange,
}: {
  m: Row
  busy: boolean
  failed: boolean
  wrong: string | undefined
  onChange: (p: ModelPolicy) => void
}) {
  const [alias, setAlias] = useState(m.alias)
  useEffect(() => setAlias(m.alias), [m.alias])
  const [offer, showOffer] = useShown(m.offer, busy, failed)
  const saveAlias = () => {
    const a = alias.trim().toLowerCase()
    setAlias(a)
    if (a === m.alias) return
    // The default alias is the absence of one.
    onChange({ alias: a === '' || a === m.defaultAlias ? undefined : a })
  }
  return (
    <li className="grid grid-cols-[auto_minmax(0,1fr)_minmax(0,1fr)] items-start gap-x-3 gap-y-2 border-hairline border-t py-3 text-ui first:border-t-0">
      <Switch
        checked={offer}
        disabled={busy || !m.downloaded}
        aria-label={`Offer ${m.id}`}
        className="row-span-2 mt-0.5"
        onCheckedChange={(v) => {
          showOffer(v)
          onChange({ offer: v })
        }}
      />
      <span className="col-span-2 min-w-0">
        <span className="block break-all">
          <Mono>{m.id}</Mono>
        </span>
        <span className={ASIDE}>
          {[
            ...(m.loaded ? ['loaded'] : []),
            ...(m.downloaded ? [] : ['not downloaded']),
            ...(m.labels.length === 0 ? ['no labels'] : m.labels),
            ...(m.sizeGb === null ? [] : [`${String(m.sizeGb)} GB`]),
          ].join(', ')}
        </span>
      </span>
      <Picker
        value={m.mode}
        options={MODE_OPTIONS}
        busy={busy}
        failed={failed}
        disabled={busy}
        className={cn(CONTROL_H, 'w-full')}
        aria-label={`Mode of ${m.id}`}
        onChange={(v) => onChange({ mode: v as ModelPolicy['mode'] })}
      />
      <Input
        value={alias}
        disabled={busy}
        aria-label={`Alias of ${m.id}`}
        placeholder={m.defaultAlias}
        className={cn(CONTROL_H, 'font-mono md:text-note')}
        onChange={(e) => setAlias(e.target.value)}
        onBlur={saveAlias}
        onKeyDown={(e) => {
          if (e.key === 'Enter') (e.target as HTMLInputElement).blur()
        }}
      />
      {wrong !== undefined && (
        <p role="alert" className="col-span-2 col-start-2 m-0 text-danger-ink">
          {wrong}
        </p>
      )}
    </li>
  )
}

/**
 * The table for one computer's Lemonade. Each row hands ONE change up; the
 * page merges it into the policy it last saved, so two quick edits do not
 * undo each other.
 */
export function ProviderModels({
  nodeId,
  kind,
  busy,
  failed,
  wrong,
  change,
}: {
  nodeId: string
  kind: ProviderKind
  busy: boolean
  failed: boolean
  /** Why this model's last change was not kept. */
  wrong: (id: string) => string | undefined
  change: (id: string, patch: ModelPolicy) => void
}) {
  const [catalog, setCatalog] = useState<Catalog | null>(null)
  // Read again after each change: what is offered, and as what, is the server's to say.
  useEffect(() => {
    if (busy) return
    let live = true
    fetchProviderModelsFn({ data: { id: nodeId, kind } }).then(
      (c) => {
        if (live) setCatalog(c)
      },
      () => {
        if (live)
          setCatalog(
            (was) =>
              was ?? { reachable: false, error: 'could not read', version: null, models: [] },
          )
      },
    )
    return () => {
      live = false
    }
  }, [nodeId, kind, busy])

  if (catalog === null) {
    return (
      <Stack className="w-full">
        <Bar w="60%" h={12} />
        <Bar w="80%" h={12} />
        <Bar w="70%" h={12} />
      </Stack>
    )
  }
  if (!catalog.reachable) {
    return (
      <span className={ASIDE}>
        It did not answer
        {catalog.error !== null
          ? ` (${catalog.error.replace('this machine', 'this computer')})`
          : ''}
        : the apps keep what they had.
      </span>
    )
  }
  return (
    <Stack className="w-full">
      <ul className="m-0 list-none p-0">
        {catalog.models.map((m) => (
          <ModelRow
            key={m.id}
            m={m}
            busy={busy}
            failed={failed}
            wrong={wrong(m.id)}
            onChange={(p) => change(m.id, p)}
          />
        ))}
      </ul>
      <span className={ASIDE}>
        {String(catalog.models.filter((m) => m.offer).length)} of {String(catalog.models.length)}{' '}
        offered
        {catalog.version !== null && `, Lemonade ${catalog.version}`}
      </span>
      <span className={cn(ASIDE, 'explain')}>
        The name is what the apps call the model; what it does is read from the model unless changed
        here. A change reaches the apps in a moment.
      </span>
    </Stack>
  )
}

/** Asks every computer for its models again and brings the gateway in step. */
export function GatewaySync() {
  type Summary = Awaited<ReturnType<typeof fetchGatewaySyncFn>>
  const [last, setLast] = useState<Summary | undefined>(undefined)
  const { run, busy, error } = useAction()
  useEffect(() => {
    fetchGatewaySyncFn().then(setLast, () => setLast(null))
  }, [])
  const did =
    last == null
      ? []
      : [
          [last.created, 'new'],
          [last.updated, 'changed'],
          [last.deleted, 'removed'],
          [last.kept, 'as before'],
          [last.skipped, 'left out'],
        ].flatMap(([list, word]) =>
          (list as unknown[]).length === 0 ? [] : [`${num((list as unknown[]).length)} ${word}`],
        )
  return (
    <Setting
      name="Models in step"
      what={
        last === undefined ? (
          'Reading…'
        ) : last === null ? (
          'Not done since the server started.'
        ) : (
          <>
            Done <Ago at={last.at} />
            {did.length > 0 && `: ${did.join(', ')}`}.
          </>
        )
      }
      wrong={error ?? last?.error ?? undefined}
      below={
        last != null &&
        last.skipped.length > 0 && (
          <ul className="m-0 mt-2 list-none p-0 text-ui text-muted-foreground">
            {last.skipped.map((s) => (
              <li key={s.alias}>
                {s.alias}: {s.why}
              </li>
            ))}
          </ul>
        )
      }
    >
      <Button
        size="sm"
        variant="outline"
        disabled={busy}
        onClick={() => run(() => runGatewaySyncFn(), { invalidate: false, onDone: setLast })}
      >
        {busy ? 'Asking…' : 'Do it now'}
      </Button>
    </Setting>
  )
}

/** The server's own model: the speech to text that also makes the subtitles. */
export function BoxProvider() {
  type Box = Awaited<ReturnType<typeof fetchBoxProvidersFn>>
  const [box, setBox] = useState<Box | null>(null)
  const [alias, setAlias] = useState('')
  const [loadError, setLoadError] = useState<string | null>(null)
  const { run, busy, error: saveError } = useAction()
  const error = saveError ?? loadError
  useEffect(() => {
    fetchBoxProvidersFn().then(
      (b) => {
        setBox(b)
        setAlias(b.policy.subgen?.models?.whisper?.alias ?? '')
      },
      (e: unknown) => {
        setLoadError(errorText(e))
      },
    )
  }, [])
  const offered = box?.policy.subgen?.offer ?? false
  const [offer, showOffer] = useShown(offered, busy, error !== null)
  const save = (next: { offer: boolean; alias: string }) => {
    run(
      async () => {
        await saveBoxProvidersFn({ data: { subgen: next } })
        return fetchBoxProvidersFn()
      },
      { invalidate: false, onDone: setBox },
    )
  }
  if (box !== null && !box.present) return null
  return (
    <Setting
      name="Speech to text"
      what="The one that makes the subtitles, on the server itself. On, the apps can use it too, by this name."
      wrong={error ?? undefined}
      wide
    >
      <Input
        className="w-40 max-w-full @max-[36rem]/page:w-auto @max-[36rem]/page:flex-1"
        value={alias}
        placeholder="whisper"
        disabled={busy || box === null}
        aria-label="The name apps use for it"
        onChange={(e) => setAlias(e.target.value)}
        onBlur={() => {
          if (alias.trim() !== (box?.policy.subgen?.models?.whisper?.alias ?? ''))
            save({ offer: offered, alias })
        }}
        onKeyDown={(e) => {
          if (e.key === 'Enter') (e.target as HTMLInputElement).blur()
        }}
      />
      <Switch
        checked={offer}
        disabled={busy || box === null}
        aria-label="Speech to text for the apps"
        onCheckedChange={(v) => {
          showOffer(v)
          save({ offer: v, alias })
        }}
      />
    </Setting>
  )
}
