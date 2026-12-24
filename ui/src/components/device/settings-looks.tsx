import { CHOSEN_KINDS, finishesFor, partsOfKind } from '../../lib/hardware/catalog'
import {
  DEFAULT_PORT,
  NODE_PROVIDER_KINDS,
  PROVIDER_NAME,
  type ProviderKind,
} from '../../lib/providers/kinds'
import type { NodeRow } from '../../lib/repo/nodes'
import { useShown } from '../../lib/shown'
import { Picker } from '../ui/picker'
import { Switch } from '../ui/switch'
import { Field, Group, PLACE, Setting } from './kit'
import { ProviderModels } from './models'
import type { PolicyEditor } from './policy'
import type { View } from './view'

// Which of its models answer, and how it is drawn.

export function Models({ ed, n }: { ed: PolicyEditor; n: NodeRow }) {
  return (
    <Group
      title="Models"
      place={PLACE('Models')}
      note="What it offers to your apps and to the chat, after the next apply."
    >
      {NODE_PROVIDER_KINDS.map((kind) => (
        <Provider key={kind} kind={kind} ed={ed} n={n} />
      ))}
    </Group>
  )
}

function Provider({ kind, ed, n }: { kind: ProviderKind; ed: PolicyEditor; n: NodeRow }) {
  const saved = ed.providerOf(kind)
  const [offer, showOffer] = useShown(saved.offer, ed.busy, ed.failed)
  const name = PROVIDER_NAME[kind]
  return (
    <Setting
      name={`Offer ${name}`}
      what="The port is where it answers on this computer."
      wide
      below={
        offer && (
          <div className="mt-3">
            <ProviderModels
              nodeId={n.id}
              kind={kind}
              busy={ed.busy}
              failed={ed.failed}
              change={(id, patch) => ed.changeModel(kind, id, patch)}
            />
          </div>
        )
      }
    >
      <Field
        label={`${name} port`}
        narrow
        value={ed.ports[kind] ?? String(DEFAULT_PORT[kind])}
        disabled={ed.busy}
        onChange={(x) => ed.setPort(kind, x)}
        onDone={() => ed.savePort(kind)}
      />
      <Switch
        checked={offer}
        disabled={ed.busy}
        onCheckedChange={(on) => {
          showOffer(on)
          ed.saveProvider(kind, { ...saved, offer: on })
        }}
        aria-label={`Offer ${name}`}
      />
    </Setting>
  )
}

const NONE = '—'

/** What nothing in a computer reports: a laptop's colour, a desktop's case, cooler and supply. */
export function Looks({ ed, v: { d } }: { ed: PolicyEditor; v: View }) {
  const { node: n, telemetry: t } = d
  const laptop = t?.machine.form === 'laptop' || n.os === 'macos'
  const finishes = finishesFor(t?.machine.board_product ?? t?.machine.model)
  const pick = (
    key: 'finish' | (typeof CHOSEN_KINDS)[number],
    name: string,
    options: { value: string; label: string }[],
  ) => (
    <Setting key={key} name={name} wide>
      <Picker
        className="w-[17rem] max-w-full @max-[36rem]/page:w-full"
        value={n.policy.hardware?.[key] ?? NONE}
        busy={ed.busy}
        failed={ed.failed}
        disabled={ed.busy}
        aria-label={name}
        options={[{ value: NONE, label: 'Not said' }, ...options]}
        onChange={(x) => ed.saveHardware(key, x === NONE ? undefined : x)}
      />
    </Setting>
  )
  if (laptop && finishes.length === 0) return null
  return (
    <Group
      title="How it looks"
      place={PLACE('How it looks')}
      note={
        laptop
          ? 'The one thing it does not say of itself.'
          : 'A computer does not report these, so you say them.'
      }
    >
      {laptop
        ? pick(
            'finish',
            'Colour',
            finishes.map((f) => ({ value: f.id, label: f.name })),
          )
        : CHOSEN_KINDS.map((kind) =>
            pick(
              kind,
              kind === 'case' ? 'Case' : kind === 'cooler' ? 'Cooler' : 'Power supply',
              partsOfKind(kind).map((p) => ({ value: p.id, label: p.name })),
            ),
          )}
    </Group>
  )
}
