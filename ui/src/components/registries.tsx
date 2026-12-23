import type { ReactNode } from 'react'
import type { ImagesData, PackagesData } from '../lib/apps/registries'
import { bytes, DASH, num } from '../lib/format'
import { useSite } from '../lib/site-context'
import { useCut } from './cut'
import { TWO } from './figure'
import { LogBoard, type LogNeighbour } from './logs'
import { OutIcon } from './out-icon'
import { PageState } from './parts'
import { Changelog } from './release-notes'
import { compareOf, ServiceHead, verdictOf } from './service-head'
import { ServiceSettingsButton } from './service-settings'
import { MONO } from './tokens'
import { Button } from './ui/button'
import { BarList, Dot, Facts, Section, Stat, StatStrip } from './viz'

// The two stores a build takes from and puts into: images (Zot) and packages (Verdaccio).

function Answers({ on, children }: { on: boolean; children: ReactNode }) {
  return (
    <PageState>
      <span className="inline-flex items-center gap-2">
        <Dot state={on ? 'ok' : 'bad'} />
        {on ? children : 'It does not answer'}
      </span>
    </PageState>
  )
}
function Open({ url, name, module }: { url: string; name: string; module: string }) {
  return (
    <>
      <Button asChild variant="outline" size="sm">
        <a href={url} target="_blank" rel="noreferrer">
          Open {name} <OutIcon />
        </a>
      </Button>
      <ServiceSettingsButton ids={[module]} label="Settings" />
    </>
  )
}
function Asked({ perHour, failed }: { perHour: number | null; failed: number | null }) {
  const bad = failed !== null && failed >= 1
  return (
    <Stat
      label="Requests an hour"
      value={perHour === null ? DASH : num(Math.round(perHour))}
      tone={bad ? 'warn' : undefined}
      sub={bad ? `${num(Math.round(failed))} an hour failed` : 'None failed'}
    />
  )
}

/** What Zot's own log cannot answer (each `note` says why). */
const ZOT_NEIGHBOURS: readonly LogNeighbour[] = [
  {
    source: { unit: 'daedalus-build@.service' },
    label: 'Builds',
    role: 'what puts images here',
    note: 'Zot knows only the images it received: one that never came is a build that never finished, and that is said here.',
  },
  {
    source: { unit: 'registry-config-render.service' },
    label: 'Its password',
    role: 'writes who may store an image',
    note: 'Runs at start. When it fails, Zot still starts and then refuses every image.',
  },
]

export function ImagesView({ d }: { d: ImagesData }) {
  const site = useSite()
  const kept = useCut(d.byRepo, 10)
  const pulled = useCut(d.pulls, 10)
  return (
    <>
      <Answers on={d.reachable}>
        {`Answers, ${bytes(d.storageBytes)} in ${num(d.repositories.length + d.cachedRepos.length)} images`}
      </Answers>
      <ServiceHead
        logo="/icon-zot.png"
        name="Zot"
        version={d.version}
        versionNote="from what it says of itself"
        verdict={verdictOf(d.gap)}
        compare={compareOf(d.gap, 'the commit it names')}
        lede="Keeps every image built here, and a copy of the ones they start from"
        actions={<Open url={d.url} name="Zot" module="registry" />}
      />
      <StatStrip>
        <Stat label="Built here" value={num(d.repositories.length)} sub="apps" />
        <Stat
          label="Copies from outside"
          value={num(d.cachedRepos.length)}
          sub="what apps start from"
        />
        <Stat
          label="Images stored"
          value={d.pushes === null ? DASH : num(d.pushes)}
          sub="since it started"
        />
        <Asked perHour={d.requestsPerHour} failed={d.errorsPerHour} />
      </StatStrip>

      <div className={`${TWO} mt-11`}>
        <Section title="What takes the room" aside={bytes(d.storageBytes)}>
          <div>
            <BarList
              items={kept.shown.map((r) => ({
                ...r,
                label: repo(r.label),
                display: bytes(r.value),
              }))}
              empty="Nothing is stored"
            />
            {kept.more}
          </div>
        </Section>
        <Section title="Taken most" aside="Since it started">
          <div>
            <BarList
              items={pulled.shown.map((p) => ({ ...p, label: repo(p.label) }))}
              empty="Nothing was taken yet"
            />
            {pulled.more}
            <p className="explain m-0 mt-3 text-muted-foreground text-note">
              Every app asks for its image every two minutes, so these climb on a quiet day too.
            </p>
          </div>
        </Section>
      </div>

      <div className={`${TWO} mt-11`}>
        <Section title="Every image" aside={num(d.repositories.length + d.cachedRepos.length)}>
          <Names here={d.repositories} copies={d.cachedRepos} failed={!d.reachable} />
        </Section>
        <Section title="How it is reached">
          <Facts
            list
            rows={[
              { k: 'Address', v: <span className={MONO}>{site.registryHost}</span> },
              { k: 'Who may take', v: 'Anyone at home, without a password' },
              { k: 'Who may store', v: 'The builder, with a password' },
              { k: 'Taken by', v: 'Each app, when it has a new version' },
            ]}
          />
        </Section>
      </div>

      <Changelog gap={d.gap} span={12} />
      <LogBoard source={{ container: 'zot' }} title="What it wrote" neighbours={ZOT_NEIGHBOURS} />
    </>
  )
}

/** "cache/iris" holds the layers the next build of iris starts from. */
const repo = (name: string): string =>
  name.startsWith('cache/') ? `${name.slice(6)}, kept layers` : name

function Names({ here, copies, failed }: { here: string[]; copies: string[]; failed: boolean }) {
  const all = [
    ...here.map((n) => [n, 'Built here'] as const),
    ...copies.map((n) => [n, 'A copy'] as const),
  ]
  const { shown, more } = useCut(all, 8)
  if (all.length === 0)
    return (
      <p className="m-0 text-muted-foreground text-ui">
        {failed ? 'The list could not be read.' : 'Nothing is stored yet.'}
      </p>
    )
  return (
    <div>
      <ul className="m-0 list-none p-0">
        {shown.map(([name, what]) => (
          <li
            key={name}
            className="flex min-h-9 items-center justify-between gap-4 border-border border-b text-ui last:border-b-0"
          >
            <span className="min-w-0 [overflow-wrap:anywhere]">{repo(name)}</span>
            <span className="flex-none text-muted-foreground">{what}</span>
          </li>
        ))}
      </ul>
      {more}
    </div>
  )
}

/** Verdaccio can answer and still be wrong; neither of these faults is in its own log. */
const VERDACCIO_NEIGHBOURS: readonly LogNeighbour[] = [
  {
    source: { unit: 'verdaccio-image-build.service' },
    label: 'Its own build',
    role: 'puts its plugins in',
    note: 'The image is made here: Verdaccio with its sign-in and list plugins. A plugin that is missing shows here and nowhere else.',
  },
  {
    source: { container: 'pocket-id' },
    label: 'Pocket ID',
    role: 'signs people in to it',
    note: 'Verdaccio asks Pocket ID once, when it starts. When that failed, signing in to npm stays broken without an error.',
  },
]

export function PackagesView({ d }: { d: PackagesData }) {
  const site = useSite()
  return (
    <>
      <Answers on={d.reachable}>
        {d.cached === null ? 'Answers' : `Answers, ${num(d.cached)} packages kept`}
      </Answers>
      <ServiceHead
        logo="/icon-verdaccio.png"
        name="Verdaccio"
        version={d.running.version}
        versionNote="from the version its image was built on"
        verdict={verdictOf(d.gap)}
        compare={compareOf(d.gap, 'the version its image was built on')}
        lede="A copy of npm at home. Every build takes its packages from here"
        actions={<Open url={d.url} name="Verdaccio" module="verdaccio" />}
      />
      <StatStrip>
        <Stat
          label="Copies from npm"
          value={d.cached === null ? DASH : num(d.cached)}
          sub={d.withTarball === null ? 'packages' : `${num(d.withTarball)} with their files`}
        />
        <Stat
          label="Versions kept"
          value={d.versions === null ? DASH : num(d.versions)}
          sub={
            d.multiVersion === null
              ? 'of those packages'
              : `${num(d.multiVersion)} packages have several`
          }
        />
        <Stat
          label="Your own"
          value={d.published === null ? DASH : num(d.published)}
          sub="packages published here"
        />
        <Asked perHour={d.requestsPerHour} failed={d.errorsPerHour} />
      </StatStrip>
      <Section title="How it is reached" className="mt-11">
        <Facts
          list
          rows={[
            { k: 'Address', v: <span className={MONO}>verdaccio.{site.baseDomain}</span> },
            { k: 'Who can reach it', v: 'At home' },
            { k: 'Sign-in', v: 'Pocket ID' },
            { k: 'Copies from', v: <span className={MONO}>registry.npmjs.org</span> },
            { k: 'Requests are counted by', v: 'Traefik: Verdaccio counts nothing itself' },
          ]}
        />
      </Section>
      <Changelog gap={d.gap} span={12} />
      <LogBoard
        source={{ container: 'verdaccio' }}
        title="What it wrote"
        neighbours={VERDACCIO_NEIGHBOURS}
      />
    </>
  )
}
