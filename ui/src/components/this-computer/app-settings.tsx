import type { ReactNode } from 'react'
import { isScheme } from '../../lib/theme'
import { Ago } from '../ago'
import { ARM_MS, ArmedConfirm } from '../armed-confirm'
import { ASIDE, Line, Mono, NOTE_SHOWN, SECTIONS, Section } from '../settings/shared'
import { SEGMENT_ITEM, SEGMENT_ITEM_ON, SEGMENT_TRACK } from '../tokens'
import { Button } from '../ui/button'
import { Switch } from '../ui/switch'
import { useArmed } from '../use-armed'
import type { Here } from './use-computer'
import { isJoined } from './words'

const ICON_IN = {
  macos: 'Show in the menu bar',
  windows: 'Show in the notification area',
  linux: 'Show in the top bar',
} as const

export function AppSettings({ here }: { here: Here }) {
  const { c, ask, busy } = here
  const s = c.dashboard?.status
  const joined = isJoined(c) && !c.controller
  const ready = s?.update_ready ?? null
  return (
    <div className={`${SECTIONS} max-w-[60rem]`}>
      <Section
        title="This app"
        rows={[
          {
            k: ICON_IN[c.platform],
            v: (
              <Line>
                <Switch
                  aria-label={ICON_IN[c.platform]}
                  checked={c.prefs.menu_bar_icon}
                  onCheckedChange={(menu_bar_icon) =>
                    ask({ do: 'prefs', change: { menu_bar_icon } })
                  }
                />
                <span className={ASIDE}>When hidden, open the app again to bring this back.</span>
              </Line>
            ),
          },
          {
            k: 'Appearance',
            v: (
              <span className={SEGMENT_TRACK}>
                {['system', 'light', 'dark'].filter(isScheme).map((theme) => (
                  <button
                    key={theme}
                    type="button"
                    aria-pressed={c.prefs.theme === theme}
                    className={`${SEGMENT_ITEM} capitalize ${c.prefs.theme === theme ? SEGMENT_ITEM_ON : ''}`}
                    onClick={() => ask({ do: 'prefs', change: { theme } })}
                  >
                    {theme}
                  </button>
                ))}
              </span>
            ),
          },
          ...(c.device === null
            ? []
            : [
                {
                  k: 'Let in by',
                  v: (
                    <Forget
                      label="Forget this box"
                      cost="The box’s screens leave this app until it is let in again. The computer stays joined."
                      onConfirm={() => ask({ do: 'forget_device' })}
                      busy={busy}
                    >
                      <Mono>{c.device.host}</Mono>
                    </Forget>
                  ),
                },
              ]),
        ]}
      />
      <Section
        title="Updates"
        rows={[
          {
            k: 'Version',
            v: (
              <Line>
                <Mono>{s?.version ?? c.app.version}</Mono>
                {s !== undefined && s.version !== c.app.version && (
                  <span className={ASIDE}>
                    this app is {c.app.version}, and restarts on the new one
                  </span>
                )}
              </Line>
            ),
          },
          ...(s === undefined
            ? []
            : [
                {
                  k: 'Update automatically',
                  v: (
                    <Line>
                      <Switch
                        aria-label="Update automatically"
                        checked={!s.manual_updates}
                        disabled={busy || !c.mayChange}
                        onCheckedChange={(on) => ask({ do: 'auto_update', on })}
                      />
                      <span className={ASIDE}>
                        {s.manual_updates
                          ? 'New versions wait here until you update.'
                          : 'A version that does not start well is undone by itself.'}
                      </span>
                    </Line>
                  ),
                },
                {
                  k: 'Last check',
                  v: (
                    <Line>
                      <Ago at={s.last_update_check} />
                      <span className={ASIDE}>{s.last_update_result}</span>
                    </Line>
                  ),
                },
                ...(s.updated_from === null
                  ? []
                  : [
                      {
                        k: 'Updated from',
                        v: (
                          <Line>
                            <Mono>{s.updated_from}</Mono>
                            <span className={ASIDE}>
                              <Ago at={s.updated_at} />
                            </span>
                          </Line>
                        ),
                      },
                    ]),
              ]),
        ]}
      >
        {s?.rolled_back != null && (
          <p className={NOTE_SHOWN}>The last update failed its checks and was rolled back.</p>
        )}
        {s?.restart_pending === true && (
          <p className={NOTE_SHOWN}>An update is installed. The service restarts to finish it.</p>
        )}
        <Button
          size="sm"
          className="self-start"
          disabled={
            busy || s === undefined || s.restart_pending || (ready !== null && !c.mayChange)
          }
          onClick={() =>
            ask(ready === null ? { do: 'check_updates' } : { do: 'update', version: ready })
          }
        >
          {ready === null ? 'Check for updates' : `Update to ${ready}`}
        </Button>
      </Section>
      <Section title="When something is wrong">
        <div className="flex flex-wrap gap-2">
          <Button size="sm" variant="outline" onClick={() => ask({ do: 'open_logs' })}>
            Open the logs
          </Button>
          <Button size="sm" variant="outline" onClick={() => ask({ do: 'show_status' })}>
            Show status
          </Button>
        </div>
      </Section>
      <Section
        title="Leave"
        rows={[
          {
            k: 'Quit the app',
            v: (
              <Forget
                label="Quit"
                cost="The service and Claude keep running. Open the app again to bring the window back."
                onConfirm={() => ask({ do: 'quit' })}
                busy={busy}
              />
            ),
          },
          ...(joined && c.platform !== 'windows'
            ? [
                {
                  k: 'Log out of the box',
                  v: (
                    <Forget
                      label="Log out"
                      cost="This computer stops reporting to the box and leaves its list. To come back, it joins and is approved again."
                      onConfirm={() => ask({ do: 'log_out' })}
                      busy={busy}
                    />
                  ),
                },
              ]
            : []),
          {
            k: 'Uninstall',
            v:
              c.platform === 'macos' ? (
                <Forget
                  label="Uninstall"
                  cost="The app, its service and its settings leave this Mac, and Claude Remote Control stops. This cannot be undone."
                  onConfirm={() => ask({ do: 'uninstall' })}
                  busy={busy}
                />
              ) : (
                <Button size="sm" variant="outline" onClick={() => ask({ do: 'uninstall' })}>
                  How to uninstall
                </Button>
              ),
          },
        ]}
      />
    </div>
  )
}

/** A button that says what it costs before it does it. */
function Forget({
  label,
  cost,
  onConfirm,
  busy,
  children,
}: {
  label: string
  cost: string
  onConfirm: () => void
  busy: boolean
  children?: ReactNode
}) {
  const [armed, arm, disarm] = useArmed(ARM_MS)
  if (armed)
    return (
      <ArmedConfirm
        cost={cost}
        confirm={label}
        disabled={busy}
        onCancel={disarm}
        onConfirm={() => {
          disarm()
          onConfirm()
        }}
        className="flex flex-col items-start gap-2"
      />
    )
  return (
    <Line>
      {children}
      <Button size="sm" variant="outline" disabled={busy} onClick={arm}>
        {label}…
      </Button>
    </Line>
  )
}
