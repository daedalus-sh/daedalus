import type { StatusDocument } from '../../host/controller/generated'
import { called, hearsAsk, waiting, waitsForPress } from '../../lib/agent/updates'
import { release } from '../../lib/format'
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
  const name = (build: string) => called(build, s)
  if (s.restart_pending) return { what: 'The new version is here. Daedalus restarts to use it.' }
  if (back !== null && s.update_ready === back.version)
    return {
      what: '',
      wrong: `${name(back.version)} did not start well here and was undone. The next one is tried again.`,
    }
  if (s.probation !== null) return { what: `${name(s.probation.version)} is being tried.` }
  const ready = s.update_ready
  if (ready !== null && ready !== s.version)
    return {
      what:
        asked === ready
          ? `Asked to move to ${name(ready)}. It does as soon as it can.`
          : waitsForPress(s)
            ? `${name(ready)} waits here.`
            : `${name(ready)} is here and is installed soon.`,
    }
  if (s.update_available !== null) return { what: `${name(s.update_available)} is on its way.` }
  return { what: s.last_update_result === null ? 'Not checked yet.' : plain(s.last_update_result) }
}

export function Updates({ v: { d, here }, ed }: { v: View; ed: PolicyEditor | null }) {
  const s = d.status
  if (s === null)
    return (
      <Group title="Updates" place={PLACE('Updates')}>
        <Setting
          name={`Daedalus ${called(d.node.agentVersion)}`}
          what="It updates by itself, unless that is off on the computer."
        />
      </Group>
    )
  const name = (build: string) => called(build, s)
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
      <Setting
        name={`Daedalus ${name(s.version)}`}
        {...said}
        wrong={ed?.wrong('agentPin') ?? wrong}
      >
        {ready !== null ? (
          <Button
            size="sm"
            disabled={!may || here?.busy === true || ed?.busy === true}
            onClick={press}
          >
            Update to {name(ready)}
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
          { k: 'Last looked', v: <Ago at={s.last_update_check} /> },
          { k: 'Build', v: release(s.version) },
          ...(s.updated_from === null
            ? []
            : [
                {
                  k: 'Before this',
                  v: (
                    <>
                      {name(s.updated_from)}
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
                      {name(s.rolled_back.version)}, <Ago at={s.rolled_back.at} />
                    </>
                  ),
                },
              ]),
          ...(here === null || here.c.app.version === s.version
            ? []
            : [
                {
                  k: 'This window',
                  v: name(here.c.app.version),
                  sub: 'It opens again on the new version by itself.',
                },
              ]),
        ]}
      />
    </Group>
  )
}
