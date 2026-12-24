import { Ago } from '../../../../components/ago'
import { type LineRow, Nothing } from '../../../../components/device/kit'
import type { App } from '../../../../host/controller/generated'
import type { NodeSystemData } from '../../../../lib/dashboard/node-system'
import { bytes, num } from '../../../../lib/format'
import { Folded, Subject, Subjects } from './facts'

/**
 * What is installed: on a PC by what it is (games, launchers, drivers, runtimes, the rest), on a
 * Mac by where it came from, as that is what updates it. A long list folds, and never hides.
 */
export function NodeSoftwareView({ d }: { d: NodeSystemData }) {
  const t = d.telemetry
  if (t === null) return null
  if (t.app_count === null)
    return (
      <Subject title="Apps">
        <Nothing>The list comes with its next full report.</Nothing>
      </Subject>
    )
  const apps = t.apps.flatMap(tidy)
  const groups = d.node.os === 'macos' ? macGroups(apps) : windowsGroups(apps)
  const said = groups.filter((g) => g.apps.length > 0)
  if (said.length === 0)
    return (
      <Subject title="Apps">
        <Nothing>Nothing was found beyond the system’s own.</Nothing>
      </Subject>
    )
  return (
    <Subjects>
      {said.map((g) => (
        <Subject key={g.title} title={g.title} note={g.note ?? num(g.apps.length)}>
          <Folded rows={g.apps.map(row)} />
        </Subject>
      ))}
    </Subjects>
  )
}

type Group = { title: string; apps: App[]; note?: string }

function windowsGroups(apps: App[]): Group[] {
  const kind = (k: App['kind']) => apps.filter((a) => a.kind === k).sort(byName)
  const games = kind('game').sort(bySize)
  const size = games.reduce((s, g) => s + (g.size_bytes ?? 0), 0)
  return [
    {
      title: 'Games',
      apps: games,
      note: size > 0 ? `${num(games.length)}, ${bytes(size)}` : num(games.length),
    },
    { title: 'Launchers', apps: kind('launcher') },
    { title: 'Drivers and tools', apps: kind('driver') },
    { title: 'What games need', apps: kind('runtime') },
    { title: 'From the Store', apps: kind('app').filter((a) => a.source === 'store') },
    { title: 'Programs', apps: kind('app').filter((a) => a.source !== 'store') },
  ]
}

function macGroups(apps: App[]): Group[] {
  const from = (s: string) => apps.filter((a) => a.source === s).sort(byName)
  const known = ['app-store', 'homebrew', 'setapp', 'apple']
  return [
    { title: 'From the App Store', apps: from('app-store') },
    { title: 'From Homebrew', apps: from('homebrew') },
    { title: 'From Setapp', apps: from('setapp') },
    {
      title: 'Downloaded',
      apps: apps.filter((a) => !known.includes(a.source ?? '')).sort(byName),
    },
    { title: 'Apple’s', apps: from('apple') },
  ]
}

const SOURCE: Record<string, string> = { steam: 'Steam', epic: 'Epic' }

/** Its version, or a game's size; who made it and since when it is here under its name. */
function row(a: App): LineRow {
  const from = [a.publisher, SOURCE[a.source ?? ''] ?? null].filter((x) => x !== null).join(', ')
  return {
    id: `${a.name}-${a.version ?? ''}-${a.source ?? ''}`,
    k: a.name,
    v: a.kind === 'game' && a.size_bytes !== null ? bytes(a.size_bytes) : a.version,
    sub:
      from === '' && a.installed_at === null ? undefined : (
        <>
          {from}
          {a.installed_at !== null && (
            <>
              {from === '' ? 'Since ' : ', since '}
              <Ago at={a.installed_at} />
            </>
          )}
        </>
      ),
  }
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

function byName(a: App, b: App): number {
  return a.name.localeCompare(b.name, undefined, { sensitivity: 'base', numeric: true })
}

function bySize(a: App, b: App): number {
  return (b.size_bytes ?? -1) - (a.size_bytes ?? -1) || byName(a, b)
}
