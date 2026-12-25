import { cn } from '../../lib/cn'
import { bytes, duration, num, pct } from '../../lib/format'
import type { NodeRow } from '../../lib/repo/nodes'
import { isScheme } from '../../lib/theme'
import { forgetNodeFn, revokeNodeFn } from '../../server/nodes'
import { Ago } from '../ago'
import { elsewhere } from '../placed/says'
import { usePlaced } from '../placed/use-placed'
import { REPORT_IS, SaveReport } from '../save-report'
import type { Here } from '../this-computer/use-computer'
import { isJoined, linkWords, plain, tunnelWords } from '../this-computer/words'
import { SEGMENT_ITEM, SEGMENT_ITEM_ON, SEGMENT_TRACK } from '../tokens'
import { Button } from '../ui/button'
import { Switch } from '../ui/switch'
import { useAction } from '../use-action'
import { both } from './belongs'
import { Costly } from './costly'
import { Fold, Group, type LineRow, Lines, PLACE, Setting } from './kit'
import { State } from './overview'
import type { View } from './view'

// What only the computer itself can do, its connection home, and how it leaves.

const ICON_IN = {
  macos: 'Icon in the menu bar',
  windows: 'Icon by the clock',
  linux: 'Icon in the top bar',
} as const

const SCHEME: Record<string, string> = { system: 'As the system', light: 'Light', dark: 'Dark' }

/** What belongs to the app and not to the server. */
export function OnlyHere({ here: { c, ask, busy } }: { here: Here }) {
  return (
    <Group title="Only on this computer" place={PLACE('Only on this computer')}>
      <Setting
        name={ICON_IN[c.platform]}
        what="Without it, open the app again to bring this window back."
      >
        <Switch
          aria-label={ICON_IN[c.platform]}
          checked={c.prefs.menu_bar_icon}
          onCheckedChange={(menu_bar_icon) => ask({ do: 'prefs', change: { menu_bar_icon } })}
        />
      </Setting>
      <Setting name="Colours" wide>
        <span className={SEGMENT_TRACK}>
          {['system', 'light', 'dark'].filter(isScheme).map((theme) => (
            <button
              key={theme}
              type="button"
              aria-pressed={c.prefs.theme === theme}
              className={cn(SEGMENT_ITEM, c.prefs.theme === theme && SEGMENT_ITEM_ON)}
              onClick={() => ask({ do: 'prefs', change: { theme } })}
            >
              {SCHEME[theme]}
            </button>
          ))}
        </span>
      </Setting>
      {c.device !== null && (
        <Costly
          name="Signed in to"
          what={c.device.host ?? 'Your home'}
          label="Forget"
          doing="Forgetting it"
          cost="Your home’s pages leave this app until you sign in again. The computer stays joined."
          busy={busy}
          onConfirm={() => ask({ do: 'forget_device' })}
        />
      )}
    </Group>
  )
}

const FOUND = {
  config: 'The address in its settings',
  dns: 'Its name on the network',
  unknown: 'Not known',
} as const

/** How what the two say to each other goes now, and what does not go so. */
const WAY = {
  direct: {
    v: 'Directly, from one to the other',
    sub: 'Everything the two say to each other. Its updates come from the release page.',
  },
  relay: {
    v: 'Through the relay, which cannot read it',
    sub: 'Everything the two say to each other. Its updates come from the release page.',
  },
  address: { v: 'To your home’s address', sub: 'There is no direct line between the two now.' },
  unknown: { v: 'Not known' },
} as const

/** Everything about how it reaches the server. */
export function Link({ v: { d, here } }: { v: View }) {
  const s = d.status
  // Turned away, how it reached home is no longer so: what it is known by stays.
  const ended = here === null && d.node.state !== 'approved'
  const l = ended ? null : (s?.controller ?? null)
  const n = d.node
  // Away, what it last said of its connection is no longer so.
  const now = here !== null || n.connected === true
  const t = l?.tunnel ?? null
  const words = here === null ? null : linkWords(here.c)
  // What a computer refuses has a group of its own, where it says so itself.
  const refused =
    (s?.allow.switches ?? []).length > 0
      ? []
      : [
          ...(s?.allow.policy_refused ?? []),
          ...(s?.allow.commands_refused ?? []).map((c) => c.what),
        ]
  const rows: LineRow[] = [
    ...(words === null
      ? []
      : [
          {
            k: 'State',
            v: (
              <State
                dot={
                  words.tone === 'ok' || words.tone === 'warn' || words.tone === 'bad'
                    ? words.tone
                    : 'off'
                }
              >
                {words.title}
              </State>
            ),
            ...(words.sub === '' ? {} : { sub: words.sub }),
          },
        ]),
    ...(l === null
      ? []
      : [
          { k: 'Home', code: l.address },
          ...(l.found_via === null ? [] : [{ k: 'Found by', v: FOUND[l.found_via] }]),
          ...(l.since === null || !now ? [] : [{ k: 'Connected', v: <Ago at={l.since} /> }]),
          // One from before the line does not say.
          ...(l.way == null || !now ? [] : [{ k: 'How it goes', ...WAY[l.way] }]),
          ...(l.error === null ? [] : [{ k: 'Last error', v: l.error }]),
          ...(l.rotated === null ? [] : [{ k: 'Your home’s key changed', v: l.rotated }]),
        ]),
    ...(n.approvedAt === null
      ? []
      : [
          {
            k: 'Joined',
            v: (
              <>
                <Ago at={n.approvedAt} />
                {n.approvedBy !== null && `, by ${n.approvedBy}`}
              </>
            ),
          },
        ]),
    { k: 'Its id', code: s?.settings.node ?? n.id },
    {
      k: 'Its key',
      code: l?.fingerprint ?? s?.settings.fingerprint ?? n.fingerprint,
    },
    ...(l?.controller_fingerprint == null
      ? []
      : [{ k: 'Your home’s key', code: l.controller_fingerprint }]),
    ...(t === null
      ? []
      : [
          {
            k: 'Away from home',
            v: !now ? (
              'Set up'
            ) : (
              <State
                dot={
                  tunnelWords(t)[0] === 'ok' ? 'ok' : tunnelWords(t)[0] === 'bad' ? 'bad' : 'warn'
                }
              >
                {t.error ?? tunnelWords(t)[1]}
              </State>
            ),
            sub: 'A private link to your home, over any network.',
          },
          { k: 'It goes to', code: t.endpoint },
          ...(t.resolved === null || t.resolved === t.endpoint
            ? []
            : [{ k: 'Found now at', code: t.resolved }]),
          { k: 'Its address there', code: t.address },
          ...(now
            ? [
                {
                  k: 'Last heard through it',
                  v:
                    t.last_handshake_secs === null
                      ? 'Not yet'
                      : `${duration(t.last_handshake_secs)} ago`,
                },
              ]
            : []),
          { k: 'Through it', v: `${bytes(t.rx_bytes)} in, ${bytes(t.tx_bytes)} out` },
        ]),
    ...(s === null || !now
      ? []
      : [
          {
            k: 'Its app',
            v: s.tray.reporting ? 'Open' : 'Closed, or nobody is logged in',
          },
        ]),
    ...(s?.santree == null || !now
      ? []
      : [{ k: 'Santree terminals', v: `${num(s.santree.open)} of ${num(s.santree.max)}` }]),
    ...(refused.length === 0
      ? []
      : [
          {
            k: 'It refuses',
            v: refused.map(plain).join(', '),
            sub: 'Its own settings file does not allow these to your home.',
          },
        ]),
  ]
  return (
    <Group title="Connection to home" place={PLACE('Connection to home')}>
      <Lines rows={rows} />
      {here !== null && t === null && l?.connected === true && here.c.platform !== 'windows' && (
        <Setting name="Reach home from away" what="Sets up a private link, on this computer only.">
          <Button
            size="sm"
            variant="outline"
            disabled={here.busy || !here.c.mayChange}
            onClick={() => here.ask({ do: 'tunnel' })}
          >
            Set it up
          </Button>
        </Setting>
      )}
      {here !== null && <Messages here={here} />}
    </Group>
  )
}

/** What travels, kind by kind, and what Daedalus itself costs here. */
function Messages({ here }: { here: Here }) {
  const d = here.c.dashboard
  if (d === null) return null
  const memory = (d.service.memory_bytes ?? 0) + (here.c.app.usage.memory_bytes ?? 0)
  return (
    <Fold title="What it sends, and what it uses" className="mt-2">
      <Lines
        rows={[
          {
            k: 'Daedalus uses',
            v: `${pct(here.cpu, 1)} of a core, ${bytes(memory)}`,
            sub: `Daedalus and this window. It has run for ${duration(d.status.uptime_secs)}.`,
          },
          ...(d.traffic?.kinds ?? []).map((k) => ({
            id: k.kind + k.dir,
            k: `${plain(k.kind)}, ${k.dir === 'out' ? 'sent' : 'received'}`,
            v: `${num(k.lines)}, ${bytes(k.bytes)}`,
            ...(k.last_at === null ? {} : { sub: <Ago at={k.last_at} /> }),
          })),
        ]}
      />
    </Fold>
  )
}

export function WhenWrong({ here }: { here: Here }) {
  return (
    <Group title="When something is wrong" place={PLACE('When something is wrong')}>
      <Setting name="Report" what={REPORT_IS}>
        <SaveReport end />
      </Setting>
      <Setting name="Log files" what="What Daedalus wrote, on this computer.">
        <Button size="sm" variant="outline" onClick={() => here.ask({ do: 'open_logs' })}>
          Open
        </Button>
      </Setting>
      <Setting name="State" what="All it says of itself, as text.">
        <Button size="sm" variant="outline" onClick={() => here.ask({ do: 'show_status' })}>
          Show
        </Button>
      </Setting>
    </Group>
  )
}

export function Leave({ here: { c, ask, busy } }: { here: Here }) {
  return (
    <Group title="Leave" place={PLACE('Leave')}>
      <Costly
        name="Quit"
        what="This window closes. Claude and the rest keep running."
        label="Quit"
        doing="Quitting"
        cost="Daedalus and Claude keep running. Open the app again to bring this window back."
        busy={busy}
        onConfirm={() => ask({ do: 'quit' })}
      />
      {isJoined(c) && !c.controller && c.platform !== 'windows' && (
        <Costly
          name="Log out"
          what="This computer leaves your home."
          label="Log out"
          doing="Logging out"
          cost="It stops reporting and leaves the list of phones and computers. To come back it joins and is approved again."
          busy={busy}
          onConfirm={() => ask({ do: 'log_out' })}
        />
      )}
      {c.platform === 'macos' ? (
        <Costly
          name="Uninstall"
          what="Daedalus and its settings leave this Mac."
          label="Uninstall"
          doing="Uninstalling"
          cost="The app and its settings go, and Claude stops here. This cannot be undone."
          busy={busy}
          danger
          onConfirm={() => ask({ do: 'uninstall' })}
        />
      ) : (
        <Setting name="Uninstall" what="Daedalus and its settings leave this computer.">
          <Button size="sm" variant="outline" onClick={() => ask({ do: 'uninstall' })}>
            How to
          </Button>
        </Setting>
      )}
    </Group>
  )
}

/** Ends a device's access. */
export function EndAccess({ n }: { n: NodeRow }) {
  const { run, busy, error } = useAction()
  const { placed } = usePlaced(!n.light)
  const apps = placed.filter((p) => p.computer === n.id && elsewhere(p)).map((p) => p.name)
  return (
    <Group title="Leave" place={PLACE('Leave')}>
      <Costly
        name="End its access"
        what="Your home stops listening to it."
        wrong={error}
        label="End access"
        doing="Ending it"
        cost={
          `${n.name} is turned away until it asks to join and you approve it again. ` +
          (apps.length === 0
            ? 'Nothing on it is removed.'
            : `${both(apps)} and ${apps.length === 1 ? 'its' : 'their'} data stay on it, where you cannot reach them from here any more. Take ${apps.length === 1 ? 'it' : 'them'} off first if you want ${apps.length === 1 ? 'it' : 'them'} elsewhere.`)
        }
        busy={busy}
        danger
        onConfirm={() => run(() => revokeNodeFn({ data: { id: n.id } }))}
      />
    </Group>
  )
}

/** The one thing left to do with a device whose access has ended. */
export function Forget({ n }: { n: NodeRow }) {
  const { run, busy, error } = useAction()
  return (
    <Group title="Access" place={PLACE('Leave')}>
      <Setting
        name="Its access has ended"
        what="Your home turns it away. Forget it, and it can ask to join again."
        wrong={error ?? undefined}
      >
        <Button
          size="sm"
          variant="outline"
          disabled={busy}
          onClick={() =>
            run(() => forgetNodeFn({ data: { id: n.id } }), { leaveTo: { to: '/computers' } })
          }
        >
          {busy ? 'Forgetting it' : 'Forget'}
        </Button>
      </Setting>
    </Group>
  )
}
