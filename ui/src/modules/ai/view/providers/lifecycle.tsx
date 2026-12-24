// Lemonade on one machine: the install the agent found and how it runs, what
// the box asks of it, and its last install — with the controls that change
// it (lifecycle-controls.tsx). Drawn for a node's Lemonade only; the box's own
// subgen is a container a rebuild manages.

import { CircleAlertIcon } from 'lucide-react'
import { Ago } from '../../../../components/ago'
import { known } from '../../../../components/device/kit'
import { TWO } from '../../../../components/figure'
import { MONO, MONO_FACE } from '../../../../components/tokens'
import { Alert, AlertDescription } from '../../../../components/ui/alert'
import { Chip, Dot, type DotState, Facts, Section, type Tone } from '../../../../components/viz'
import type { LifecyclePhase } from '../../../../host/controller/generated'
import { cn } from '../../../../lib/cn'
import { DASH } from '../../../../lib/format'
import {
  installText,
  type LifecycleFacts,
  processText,
  unmanagedInstall,
} from '../../../../lib/providers/lifecycle-text'
import { toneStyle } from '../../../../lib/tone'
import type { ProviderMachine } from '../../data/providers'
import { LifecycleControls, underWay } from './lifecycle-controls'

/** Two spellings of one release ("v2026.40.0", "2026.40.0") are the same release. */
const sameVersion = (a: string | null | undefined, b: string | null | undefined) =>
  a != null && b != null && a.replace(/^v/, '') === b.replace(/^v/, '')

const STARTUP = { enabled: 'Yes', disabled: 'No', missing: 'Not set up' } as const

const PHASE: Record<LifecyclePhase, { label: string; tone: Tone }> = {
  downloading: { label: 'Downloading', tone: 'info' },
  stopping: { label: 'Stopping it', tone: 'info' },
  installing: { label: 'Installing', tone: 'info' },
  verifying: { label: 'Checking it', tone: 'info' },
  wiring: { label: 'Setting it up', tone: 'info' },
  powering: { label: 'Starting', tone: 'info' },
  rolling_back: { label: 'Going back', tone: 'warn' },
  done: { label: 'Done', tone: 'ok' },
  failed: { label: 'Failed', tone: 'bad' },
  rolled_back: { label: 'Rolled back', tone: 'warn' },
}

/** The page's facts for the install and process lines (lib/providers/lifecycle-text.ts). */
function factsOf(m: ProviderMachine): LifecycleFacts {
  const g = m.managed
  return {
    speaks: m.speaksLifecycle,
    present: m.presence !== null,
    reported: m.reported,
    running: m.presence?.running === true,
    install: g?.install,
    pid: g?.pid,
    session: g?.session,
    owner: g?.owner,
  }
}

export function LifecycleBoard({ m }: { m: ProviderMachine }) {
  const g = m.managed
  const running = m.presence?.running === true
  const [state, word]: [DotState, string] = underWay(g?.lifecycle?.phase)
    ? ['run', 'Installing']
    : running
      ? ['ok', 'Running']
      : m.presence !== null
        ? ['off', 'Stopped']
        : ['off', m.reported ? 'Not installed' : 'Not known']
  const facts = factsOf(m)
  const install = installText(facts)

  return (
    <Section
      title={
        <span className="inline-flex items-center gap-2.5">
          <img src="/icon-lemonade.webp" alt="" width={22} height={22} className="size-[22px]" />
          {m.kindName}
        </span>
      }
      aside={
        <span className="inline-flex items-center gap-2">
          <Dot state={state} />
          {word}
        </span>
      }
    >
      <div className={TWO}>
        <Facts
          list
          rows={known([
            {
              k: 'Installed',
              v:
                install.tone === null ? (
                  install.text
                ) : (
                  <span className="text-(--tone-ink)" style={toneStyle(install.tone)}>
                    {install.text}
                  </span>
                ),
            },
            { k: 'Version', v: m.version ?? DASH },
            // The installer and the pin only in their own words when they differ
            // from what runs: the same number four times down a board says it once.
            {
              k: 'Installer',
              v: sameVersion(g?.install?.installer_version, m.version)
                ? 'The same version'
                : (g?.install?.installer_version ?? DASH),
            },
            { k: 'Starts on its own', v: g?.startup == null ? DASH : STARTUP[g.startup] },
            { k: 'Process', v: processText(facts) },
            {
              k: 'Held at',
              v:
                m.asked?.pin == null
                  ? 'Nothing, takes the newest'
                  : sameVersion(m.asked.pin, m.version)
                    ? 'This version'
                    : m.asked.pin,
            },
          ])}
        />
        <div className="flex min-w-0 flex-col gap-4">
          <Notices m={m} />
          <LifecycleControls m={m} />
          <LastInstall m={m} />
        </div>
      </div>
      <p className="explain">
        Daedalus on that computer does the work: it takes the version from GitHub, checks that it
        arrived whole, installs it and waits until it answers. When it does not, the last good one
        comes back. Start and Stop last: it is started again if it stops, unless someone there
        closed it.
      </p>
    </Section>
  )
}

/** The states that explain a button that does not work, said before anyone presses one. */
function Notices({ m }: { m: ProviderMachine }) {
  const g = m.managed
  const notes: string[] = []
  if (g?.noUserSession === true) {
    notes.push(
      'Nobody is signed in on it. On Windows it runs only while someone is, and starts with the next sign-in.',
    )
  }
  if (g?.manualOff === true) {
    notes.push(
      'Someone closed it there. It stays off until the next sign-in, or until you press Start.',
    )
  }
  if (m.speaksLifecycle === false) {
    notes.push(
      'Daedalus on this computer is too old to install, update, start or stop it. Update it there; the rest then shows here.',
    )
  }
  if (unmanagedInstall(factsOf(m))) {
    notes.push(
      'It was installed in a way Daedalus cannot manage. Remove it there once and press Install here; its models and settings stay.',
    )
  }
  if (notes.length === 0) return null
  return (
    <Alert variant="warning">
      <CircleAlertIcon />
      <AlertDescription>
        {notes.map((n) => (
          <p key={n} className="m-0">
            {n}
          </p>
        ))}
      </AlertDescription>
    </Alert>
  )
}

/* The installer's log: a disclosure, like a release entry. */
const LOG_SUMMARY =
  'cursor-pointer list-none text-note text-muted-foreground hover:text-foreground [&::-webkit-details-marker]:hidden'
const LOG =
  'mt-2 max-h-[18rem] overflow-auto rounded-lg bg-raised p-3 text-note text-subdued whitespace-pre-wrap'

/** The last install or update, as the agent's journal holds it. */
function LastInstall({ m }: { m: ProviderMachine }) {
  const l = m.managed?.lifecycle
  if (l == null) return null
  const p = PHASE[l.phase]
  return (
    <section className="border-hairline border-t pt-3">
      <div className="flex flex-wrap items-baseline gap-2 text-ui">
        <span className="text-muted-foreground">Last installed</span>
        <span className={cn(MONO, 'whitespace-nowrap')}>
          {l.from_version === null ? '' : `${l.from_version} → `}
          {l.version}
        </span>
        <Chip tone={p.tone}>{p.label}</Chip>
        <span className="text-note text-muted-foreground">
          <Ago at={l.at} />
        </span>
      </div>
      {/* "v2026.40.0 is running" after a done install restates the line above. */}
      {l.message !== '' &&
        !(l.phase === 'done' && sameVersion(l.message.split(' ')[0], m.version)) && (
          <p className="m-0 mt-1 text-ui text-subdued">{l.message}</p>
        )}
      {l.vanished.length > 0 && (
        <Alert variant="warning" className="mt-2">
          <CircleAlertIcon />
          <AlertDescription>
            <p className="m-0">
              These models went away with this version, and nothing answers to their names now:{' '}
              <span className={MONO}>{l.vanished.join(', ')}</span>.
            </p>
          </AlertDescription>
        </Alert>
      )}
      {l.log_tail.length > 0 && (
        <details className="group mt-2">
          <summary className={LOG_SUMMARY}>
            What the installer wrote, last {l.log_tail.length} lines
          </summary>
          <pre className={cn(MONO_FACE, LOG)}>{l.log_tail.join('\n')}</pre>
        </details>
      )}
    </section>
  )
}
