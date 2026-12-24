import {
  DEFAULT_PORT,
  NODE_PROVIDER_KINDS,
  PROVIDER_NAME,
  type ProviderKind,
} from '../../lib/providers/kinds'
import type { NodeRow } from '../../lib/repo/nodes'
import { useShown } from '../../lib/shown'
import { Switch } from '../ui/switch'
import { deniedWords } from './allowed'
import { Field, Group, PLACE, Setting } from './kit'
import { ProviderModels } from './models'
import type { PolicyEditor } from './policy'

// Which of its models answer.

export function Models({
  ed,
  n,
  off,
  here,
}: {
  ed: PolicyEditor
  n: NodeRow
  /** The switch on the computer that stands in the way. */
  off: string | null
  here: boolean
}) {
  return (
    <Group
      title="Models"
      place={PLACE('Models')}
      note={
        off === null
          ? 'What it offers to your apps and to the chat, after the next apply.'
          : deniedWords(off, here)
      }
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
      wrong={ed.portBad(kind) ? 'A port is a number from 1 to 65535.' : ed.wrong('providers')}
      wide
      below={
        offer && (
          <div className="mt-3">
            <ProviderModels
              nodeId={n.id}
              kind={kind}
              busy={ed.busy}
              failed={ed.failed}
              wrong={(id) => ed.wrong(`model ${id}`)}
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
        saved={String(saved.port)}
        disabled={ed.busy}
        invalid={ed.portBad(kind)}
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
