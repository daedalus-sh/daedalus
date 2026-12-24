import type { StatusDocument } from '../../host/controller/generated'
import { hearsAsk, waiting, waitsForPress } from '../../lib/agent/updates'
import { Ago } from '../ago'
import { NodeCommandButton } from '../node-command'
import { plain } from '../this-computer/words'
import { Button } from '../ui/button'
import { Switch } from '../ui/switch'
import { Group, Lines, PLACE, Setting } from './kit'
import type { PolicyEditor } from './policy'
import type { View } from './view'

// Its Daedalus: which one runs, which waits, and who decides.

/** The one sentence on its version: what happens next, or what went wrong. */
function versionWords(s: StatusDocument, asked: string | null): { what: string; wrong?: string } {
  const back = s.rolled_back
  if (s.restart_pending) return { what: 'The new version is here. Daedalus restarts to use it.' }
  if (back !== null && s.update_ready === back.version)
    return {
      what: '',
      wrong: `${back.version} did not start well here and was undone. The next one is tried again.`,
    }
  if (s.probation !== null) return { what: `${s.probation.version} is being tried.` }
  const ready = s.update_ready
  if (ready !== null && ready !== s.version)
    return {
      what:
        asked === ready
          ? `Asked to move to ${ready}. It does as soon as it can.`
          : waitsForPress(s)
            ? `${ready} waits here.`
            : `${ready} is here and is installed soon.`,
    }
  if (s.update_available !== null) return { what: `${s.update_available} is on its way.` }
  return { what: s.last_update_result === null ? 'Not checked yet.' : plain(s.last_update_result) }
}

export function Updates({ v: { d, here }, ed }: { v: View; ed: PolicyEditor | null }) {
  const s = d.status
  if (s === null)
    return (
      <Group title="Updates" place={PLACE('Updates')}>
        <Setting
          name={`Daedalus ${d.node.agentVersion}`}
          what="It updates by itself, unless that is off on the computer."
        />
      </Group>
    )
  const asked = ed?.agentPin ?? null
  const ready = waiting(s, here === null ? asked : null)
  const may = here === null || here.c.mayChange
  const { wrong, ...said } = versionWords(s, here === null ? asked : null)
  const press = () => {
    if (ready === null) return
    if (here !== null) here.ask({ do: 'update', version: ready })
    else ed?.applyAgent(ready)
  }
  return (
    <Group title="Updates" place={PLACE('Updates')}>
      <Setting name={`Daedalus ${s.version}`} {...said} wrong={ed?.wrong('agentPin') ?? wrong}>
        {ready !== null ? (
          <Button
            size="sm"
            disabled={!may || here?.busy === true || ed?.busy === true}
            onClick={press}
          >
            Update to {ready}
          </Button>
        ) : here !== null ? (
          <Button
            size="sm"
            variant="outline"
            disabled={here.busy || s.restart_pending}
            onClick={() => here.ask({ do: 'check_updates' })}
          >
            Check now
          </Button>
        ) : (
          hearsAsk(s.version) && (
            <NodeCommandButton
              id={d.node.id}
              command="check_update"
              label="Check now"
              doing="Asking it"
              done="It looks for a new version now."
            />
          )
        )}
      </Setting>
      <Setting
        name="Update automatically"
        what={
          here === null
            ? 'Changed on the computer itself.'
            : 'A version that does not start well is undone by itself.'
        }
      >
        {here === null ? (
          <span className="text-body text-muted-foreground">{waitsForPress(s) ? 'Off' : 'On'}</span>
        ) : (
          <Switch
            aria-label="Update automatically"
            checked={!s.manual_updates}
            disabled={here.busy || !here.c.mayChange}
            onCheckedChange={(on) => here.ask({ do: 'auto_update', on })}
          />
        )}
      </Setting>
      <Lines
        rows={[
          { k: 'Last check', v: <Ago at={s.last_update_check} /> },
          ...(s.updated_from === null
            ? []
            : [
                {
                  k: 'Before this',
                  v: (
                    <>
                      {s.updated_from}
                      {s.updated_at !== null && (
                        <>
                          , until <Ago at={s.updated_at} />
                        </>
                      )}
                    </>
                  ),
                },
              ]),
          ...(s.rolled_back === null
            ? []
            : [
                {
                  k: 'Undone',
                  v: (
                    <>
                      {s.rolled_back.version}, <Ago at={s.rolled_back.at} />
                    </>
                  ),
                },
              ]),
          ...(here === null || here.c.app.version === s.version
            ? []
            : [
                {
                  k: 'This window',
                  v: here.c.app.version,
                  sub: 'It opens again on the new version by itself.',
                },
              ]),
        ]}
      />
    </Group>
  )
}
