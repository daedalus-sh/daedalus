import { GitCommitHorizontal, Hammer, Images as Pictures, Webhook, Wrench } from 'lucide-react'
import type { BuilderData } from '../../lib/apps/replies'
import { called } from '../../lib/called'
import { bytes, num } from '../../lib/format'
import { Face, Row } from '../home/rows'
import { ImageRow } from '../image-row'
import { PANEL_TITLE, PageState, PanelPart, PartRows } from '../parts'
import { MONO } from '../tokens'
import { Dot, Facts } from '../viz'
import { Deliveries, GithubSection, Reported } from './builder-github'
import { AppsBuilt, BuildFigures, FailedBuilds } from './builder-history'
import { Machinery } from './builder-machinery'
import { isBuilding, NowBuilding, useBuilding } from './builder-now'

// Server › Builds: what is built now, how each app's builds went, and how GitHub reaches the builder.
// What it builds with, the machinery under it and every message to and from GitHub open beside the page.

export type Builder = BuilderData

export function BuilderView({ d }: { d: Builder }) {
  const now = useBuilding(d.now)
  const on = now.filter(isBuilding)
  const waits = now.length - on.length
  const m = d.machinery
  const facts = m.facts
  const well = m.missing === null && facts?.buildkit.reachable === true
  return (
    <>
      <PageState>
        <span className="inline-flex items-center gap-2">
          <Dot state={on.length > 0 ? 'run' : well ? 'ok' : m.missing === null ? 'bad' : 'warn'} />
          {on.length > 0
            ? `${on.map((b) => b.app).join(' and ')} ${on.length === 1 ? 'is' : 'are'} building`
            : !well
              ? m.missing === null
                ? 'The builder does not answer'
                : 'The builder has not reported lately'
              : 'Ready, nothing is building'}
          {waits > 0 && `, ${num(waits)} ${waits === 1 ? 'waits' : 'wait'}`}
        </span>
      </PageState>
      <NowBuilding builds={now} />
      <AppsBuilt h={d.history} />
      <FailedBuilds h={d.history} />
      <BuildFigures h={d.history} />
      <GithubSection g={d.github} />

      <PanelPart
        of="service"
        face={<Face icon={Hammer} />}
        name="Builder"
        what="BuildKit, its store and what guards it"
        value={facts?.buildkit.version}
        state={facts === null ? 'It has not reported' : `${bytes(facts.storage.usedBytes)} kept`}
      >
        <Machinery m={m} />
      </PanelPart>
      <Tools d={d} />
      <PanelPart
        of="more"
        face={<Face icon={Webhook} />}
        name="What GitHub told us"
        what="Every push and event of the week"
        value={num(d.github.deliveries.length)}
        state="The last week"
      >
        <Deliveries g={d.github} />
      </PanelPart>
      <PanelPart
        of="more"
        face={<Face icon={GitCommitHorizontal} />}
        name="What we told GitHub"
        what="How each build went, beside its commit"
        value={num(d.github.reported.length)}
        state={`The last ${num(d.github.reported.length)} builds`}
      >
        <Reported g={d.github} />
      </PanelPart>
      <PartRows of="service">
        <Row
          to={{ to: '/c/$category', params: { category: 'system' }, search: { tab: 'shotter' } }}
          face={<Face owner={{ kind: 'module', id: 'shotter', name: 'Shotter' }} icon={Pictures} />}
          name="Browser runs"
          what="Opens a new version and looks at it"
        />
      </PartRows>
    </>
  )
}

/** What a build is made with, and what each app keeps between two builds. */
function Tools({ d }: { d: Builder }) {
  const { rows, status, apps } = d.toolchain
  const facts = d.machinery.facts
  return (
    <PanelPart
      of="service"
      face={<Face icon={Wrench} />}
      name="Build tools"
      what={
        rows.length === 0
          ? 'Their versions are not published'
          : rows.map((r) => called(r.container)).join(', ')
      }
      state="They move with Daedalus itself"
    >
      {rows.length > 0 && (
        <ul className="m-0 flex list-none flex-col p-0">
          {rows.map((r) => (
            <ImageRow key={r.container} r={r} status={status} />
          ))}
        </ul>
      )}
      <section>
        <h3 className={PANEL_TITLE}>Kept between two builds</h3>
        <div className="mt-3">
          {facts === null ? (
            <p className="m-0 text-muted-foreground text-ui">The builder has not reported.</p>
          ) : facts.mise.length === 0 ? (
            <p className="m-0 text-muted-foreground text-ui">No app keeps anything yet.</p>
          ) : (
            <Facts
              list
              rows={[...facts.mise]
                .sort((a, b) => (b.bytes ?? 0) - (a.bytes ?? 0))
                .map((m) => ({
                  k: apps.includes(m.app) ? m.app : `${m.app}, no such app`,
                  v: <span className={MONO}>{bytes(m.bytes)}</span>,
                }))}
            />
          )}
        </div>
      </section>
    </PanelPart>
  )
}
