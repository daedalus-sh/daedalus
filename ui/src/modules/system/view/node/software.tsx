import { type ReactNode, useState } from 'react'
import { Ago } from '../../../../components/ago'
import { Button } from '../../../../components/ui/button'
import { Board, BoardGrid, Chip } from '../../../../components/viz'
import type { App } from '../../../../host/controller/generated'
import { cn } from '../../../../lib/cn'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { bytes, DASH, num } from '../../../../lib/format'
import { CAPTION, EMPTY, LIST, MONO, NOTE, ROW, ROW_MAIN, ROW_SIDE } from './shared'

/* ── Software / Apps ──────────────────────────────────────────────────── */

/**
 * What is installed: on a PC by what it is (games, launchers, drivers, runtimes, the rest), on a
 * Mac by where it came from, as that is what updates it. The full list folds, and never hides.
 */
export function NodeSoftwareView({ d }: { d: NodeSystemData }) {
  const t = d.telemetry
  if (t === null) return null
  const mac = d.node.os === 'macos'
  const apps = t.apps.flatMap(tidy)
  const none = t.app_count === null

  if (none) {
    return (
      <BoardGrid>
        <Board title={mac ? 'Apps' : 'Software'} span={12}>
          <p className={EMPTY}>The list comes with the next full report.</p>
        </Board>
      </BoardGrid>
    )
  }

  return mac ? <MacApps d={d} apps={apps} /> : <WindowsSoftware d={d} apps={apps} />
}

function WindowsSoftware({ d, apps }: { d: NodeSystemData; apps: App[] }) {
  const t = d.telemetry
  const games = apps.filter((a) => a.kind === 'game')
  const launchers = apps.filter((a) => a.kind === 'launcher')
  const drivers = apps.filter((a) => a.kind === 'driver')
  const runtimes = apps.filter((a) => a.kind === 'runtime')
  const store = apps.filter((a) => a.kind === 'app' && a.source === 'store')
  const rest = apps.filter((a) => a.kind === 'app' && a.source !== 'store')
  const gameBytes = games.reduce((s, g) => s + (g.size_bytes ?? 0), 0)

  return (
    <BoardGrid>
      <Board
        title={games.length === 0 ? 'Games' : `${num(games.length)} games`}
        span={4}
        aside={gameBytes > 0 ? <span className={NOTE}>{bytes(gameBytes)}</span> : undefined}
      >
        <AppList
          apps={[...games].sort(bySize)}
          empty="None found."
          side={(a) => (a.size_bytes === null ? sourceName(a.source) : bytes(a.size_bytes))}
          fold={12}
        />
      </Board>

      <Board
        title={launchers.length === 0 ? 'Launchers' : `${num(launchers.length)} launchers`}
        span={4}
      >
        <AppList apps={launchers} empty="None installed." side={version} />
      </Board>

      <Board
        title={drivers.length === 0 ? 'Drivers & tools' : `${num(drivers.length)} drivers & tools`}
        span={4}
      >
        <AppList apps={drivers} empty="None found." side={version} />
      </Board>

      <Board
        title={runtimes.length === 0 ? 'Runtimes' : `${num(runtimes.length)} runtimes`}
        span={6}
      >
        <AppList apps={[...runtimes].sort(byName)} empty="None found." side={version} />
      </Board>

      <Board
        title={store.length === 0 ? 'From the Store' : `${num(store.length)} from the Store`}
        span={6}
      >
        <AppList apps={store} empty="Nothing beyond Windows’ own." side={version} />
      </Board>

      <Board
        title={rest.length === 0 ? 'Programs' : `${num(rest.length)} programs`}
        span={12}
        aside={<span className={NOTE}>{num(t?.app_count ?? apps.length)} in all</span>}
      >
        <AppList
          apps={[...rest].sort(byName)}
          empty="Nothing else."
          side={(a) => {
            const text = [a.version, a.publisher].filter((x): x is string => x !== null).join(', ')
            if (a.installed_at === null) return text
            return (
              <>
                {text === '' ? '' : `${text}, `}
                <Ago at={a.installed_at} />
              </>
            )
          }}
          fold={16}
        />
      </Board>
    </BoardGrid>
  )
}

function MacApps({ d, apps }: { d: NodeSystemData; apps: App[] }) {
  const t = d.telemetry
  const appStore = apps.filter((a) => a.source === 'app-store')
  const brew = apps.filter((a) => a.source === 'homebrew')
  const setapp = apps.filter((a) => a.source === 'setapp')
  const apple = apps.filter((a) => a.source === 'apple')
  const loose = apps.filter(
    (a) => !['app-store', 'homebrew', 'setapp', 'apple'].includes(a.source ?? ''),
  )

  return (
    <BoardGrid>
      <Board
        title={appStore.length === 0 ? 'App Store' : `${num(appStore.length)} from the App Store`}
        span={4}
      >
        <AppList
          apps={[...appStore].sort(byName)}
          empty="Nothing from the App Store."
          side={version}
        />
      </Board>

      <Board title={brew.length === 0 ? 'Homebrew' : `${num(brew.length)} from Homebrew`} span={4}>
        <AppList apps={[...brew].sort(byName)} empty="No cask is installed." side={version} />
      </Board>

      <Board
        title={
          loose.length + setapp.length === 0
            ? 'Downloaded'
            : `${num(loose.length + setapp.length)} downloaded`
        }
        span={4}
      >
        <AppList
          apps={[...loose, ...setapp].sort(byName)}
          empty="Nothing dragged into the Applications folder."
          side={(a) =>
            a.source === 'setapp'
              ? `Setapp${a.version === null ? '' : `, ${a.version}`}`
              : version(a)
          }
        />
      </Board>

      {apple.length > 0 && (
        <Board title={`${num(apple.length)} of Apple’s`} span={12}>
          <AppList apps={[...apple].sort(byName)} empty="" side={version} fold={12} />
        </Board>
      )}
      <p className={cn(CAPTION, 'col-span-12')}>{num(t?.app_count ?? apps.length)} apps in all.</p>
    </BoardGrid>
  )
}

function AppList({
  apps,
  empty,
  side,
  fold = 40,
}: {
  apps: App[]
  empty: string
  side: (a: App) => ReactNode
  /** Past this many, the rest wait behind a button. */
  fold?: number
}) {
  const [open, setOpen] = useState(false)
  if (apps.length === 0) return <p className={EMPTY}>{empty}</p>
  const shown = open ? apps : apps.slice(0, fold)
  return (
    <>
      <ul className={LIST}>
        {shown.map((a) => (
          <li key={`${a.name}-${a.version ?? ''}-${a.source ?? ''}`} className={ROW}>
            <span className={ROW_MAIN}>{a.name}</span>
            <span className={ROW_SIDE}>{side(a)}</span>
          </li>
        ))}
      </ul>
      {apps.length > fold && (
        <div className="flex items-center gap-2">
          <Button type="button" variant="outline" size="sm" onClick={() => setOpen((v) => !v)}>
            {open ? 'Fewer' : `All ${num(apps.length)}`}
          </Button>
          {!open && <Chip tone="muted">{num(apps.length - fold)} more</Chip>}
        </div>
      )}
    </>
  )
}

// Store packages Windows registers beside the Xbox app — its overlays and
// sign-in helper — are parts of it, not things anyone launches.
const XBOX_PARTS =
  /^Xbox(\.TCUI|GameOverlay|GamingOverlay|IdentityProvider|SpeechToTextOverlay|GameCallableUI)$/i
const LAUNCHERS =
  /^(Battle\.net|Steam|Epic Games Launcher|GOG GALAXY|Ubisoft Connect|EA app|Riot Client|Xbox|GamingApp)$/i
// Of Microsoft's own Store packages, the ones a person chose to have.
// The rest — Cortana's package id, the Bing tiles, the codec extensions,
// Get Help — is Windows furniture, and a list of it says nothing.
const MICROSOFT_KEEP =
  /^(Xbox|GamingApp|Minecraft\w*|PowerToys|Windows ?Terminal|Teams|MicrosoftTeams|Office\w*|OneNote|Copilot)$/i

/**
 * The computer's own sorting, corrected where a name fooled it: Battle.net
 * is a launcher whatever ".net" suggests, the Store's "GamingApp" is the
 * Xbox app, the Xbox app's own helper packages are not apps at all, and
 * Microsoft's own Store packages are kept only where they are apps.
 */
function tidy(a: App): App[] {
  if (XBOX_PARTS.test(a.name)) return []
  if (
    a.source === 'store' &&
    /microsoft/i.test(a.publisher ?? '') &&
    !MICROSOFT_KEEP.test(a.name)
  ) {
    return []
  }
  const name = a.name === 'GamingApp' ? 'Xbox' : a.name
  const kind = LAUNCHERS.test(name) ? 'launcher' : a.kind
  return [name === a.name && kind === a.kind ? a : { ...a, name, kind }]
}

const version = (a: App): ReactNode =>
  a.version === null ? DASH : <span className={MONO}>{a.version}</span>

function sourceName(s: string | null): string {
  return s === 'steam' ? 'Steam' : s === 'epic' ? 'Epic' : s === 'store' ? 'Store' : DASH
}

function byName(a: App, b: App): number {
  return a.name.localeCompare(b.name, undefined, { sensitivity: 'base', numeric: true })
}

function bySize(a: App, b: App): number {
  return (b.size_bytes ?? -1) - (a.size_bytes ?? -1) || byName(a, b)
}
