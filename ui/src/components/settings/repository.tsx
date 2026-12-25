import type { ReactNode } from 'react'
import type { BoxSettings } from '../../core/settings/types'
import type { SiteEdit, SiteState } from '../../core/site'
import type { RepoFacts } from '../../host/contract/domains/repo'
import { Ago } from '../ago'
import { type DotState, Section } from '../viz'
import { SettingRow, StateWord } from './parts'
import { Mono, NOTE_SHOWN, SECTIONS, SourceNote } from './shared'
import { FirstWrite, Saving, SiteFiles } from './site-dir'

// Settings › Site files: what this home is, written down. The files Daedalus writes (`site/`, the
// data a rebuild reads), the repository they are in, and whether what runs is what is saved. Facts
// from the server's own look at the repository, every five minutes; the files themselves never come
// here.

export function Repository({
  settings,
  site,
  edit,
}: {
  settings: BoxSettings
  /** Null while the files are still being compared. */
  site: SiteState | null
  edit: SiteEdit
}) {
  const r = settings.repository
  const f = r.facts
  const says = notes(r)
  // An update of an image is saved by Daedalus too, and is not an Apply: then the two are told apart.
  const applied = r.applyStatus.commit
  const same = f.lastApply === null || !applied || f.lastApply.rev.startsWith(applied)
  return (
    <div className={SECTIONS}>
      {!f.site.exists && <FirstWrite path={f.site.path} />}
      <Section title="Now" place="settings/files#Repository">
        <div>
          <SettingRow name="Saved" note={head(f.head, 'Nothing is saved yet')}>
            <Saved facts={f} />
          </SettingRow>
          <SettingRow
            name="On GitHub"
            note={
              [repoName(f.remote), f.upstream?.ref].filter(Boolean).join(', ') ||
              'It is kept nowhere else'
            }
          >
            <Upstream upstream={f.upstream} />
          </SettingRow>
          <SettingRow
            name="What runs"
            place="settings/files#What runs"
            note={<Runs repository={r} />}
          >
            <RunsState repository={r} />
          </SettingRow>
          {!same && (
            <SettingRow name="Last change Daedalus made" note={head(f.lastApply, '')}>
              <StateWord state="ok">Saved</StateWord>
            </SettingRow>
          )}
          <SettingRow
            name="Last Apply"
            note={
              same ? (
                head(f.lastApply, 'There was none yet')
              ) : (
                <>
                  Saved as <Mono className="text-note">{r.applyStatus.commit?.slice(0, 8)}</Mono>
                </>
              )
            }
          >
            <LastApply status={r.applyStatus} />
          </SettingRow>
          <SettingRow name="Where it is" note="The folder on the home computer, and its branch">
            <span className="text-right text-ui">
              <Mono className="text-note">{f.path}</Mono>
              {f.branch !== null && <span className="block text-muted-foreground">{f.branch}</span>}
            </span>
          </SettingRow>
        </div>
        {says.map((s) => (
          <p key={s} className={`${NOTE_SHOWN}`}>
            {s}
          </p>
        ))}
      </Section>
      {f.site.exists && (
        <Section title="Files" place="settings/files#Site files">
          <SiteFiles dir={f.site} site={site} />
        </Section>
      )}
      <Saving dir={f.site} site={site} edit={edit} git={r.git} />
      <SourceNote
        meta={r.meta}
        file="/repo/repo.json"
        producer="daedalus-repo-snapshot every 5 minutes"
      />
    </div>
  )
}

type Repo = BoxSettings['repository']

/** `git@github.com:owner/repo.git` as owner/repo; an address of another shape stays as it is. */
const repoName = (remote: string | null) =>
  remote?.replace(/^(git@github\.com:|https:\/\/github\.com\/)/, '').replace(/\.git$/, '') ?? null

const runningOf = (r: Repo) => r.runningRevision?.replace(/-dirty$/, '') ?? null

function head(c: RepoFacts['head'], none: string): ReactNode {
  if (c === null) return none
  return (
    <>
      {c.subject}
      <span className="block text-note">
        <Mono className="text-note">{c.rev.slice(0, 8)}</Mono>, <Ago at={c.committedAt} />
      </span>
    </>
  )
}

/** What a state above asks of you, when it asks something. */
function notes(r: Repo): string[] {
  const f = r.facts
  const running = runningOf(r)
  return [
    ...(f.tree.untracked > 0
      ? [
          'A rebuild cannot see a new file until Git knows it. Add it first, or the build says the file is not there.',
        ]
      : []),
    ...(f.upstream !== null && f.upstream.ahead > 0
      ? ['What is not on GitHub yet is only on this disk, and nothing copies this folder.']
      : []),
    ...(running !== null && f.head !== null && f.head.rev !== running
      ? ['More was saved since the last rebuild. That is normal; the next Apply brings it in.']
      : []),
  ]
}

function Saved({ facts: f }: { facts: RepoFacts }) {
  const { modified, untracked } = f.tree
  if (modified + untracked === 0) return <StateWord state="ok">All of it</StateWord>
  return (
    <StateWord state="warn">
      {[
        ...(modified > 0 ? [`${String(modified)} changed`] : []),
        ...(untracked > 0 ? [`${String(untracked)} new`] : []),
      ].join(', ')}
    </StateWord>
  )
}

function Upstream({ upstream: u }: { upstream: RepoFacts['upstream'] }) {
  if (u === null) return <StateWord state="off">Nowhere</StateWord>
  if (u.ahead === 0 && u.behind === 0) return <StateWord state="ok">The same</StateWord>
  return (
    <StateWord state={u.ahead > 0 ? 'warn' : 'run'}>
      {[
        ...(u.ahead > 0 ? [`${String(u.ahead)} not sent`] : []),
        ...(u.behind > 0 ? [`${String(u.behind)} to fetch`] : []),
      ].join(', ')}
    </StateWord>
  )
}

function Runs({ repository: r }: { repository: Repo }) {
  const running = runningOf(r)
  if (running === null) return 'What it was built from is not known'
  return (
    <>
      Built from <Mono className="text-note">{running.slice(0, 8)}</Mono>
    </>
  )
}

function RunsState({ repository: r }: { repository: Repo }) {
  const running = runningOf(r)
  if (running === null || r.facts.head === null) return <StateWord state="off">Not known</StateWord>
  return r.facts.head.rev === running ? (
    <StateWord state="ok">What is saved</StateWord>
  ) : (
    <StateWord state="warn">Older than what is saved</StateWord>
  )
}

/** What the outcomes that are not simply "went well" are called. */
const OUTCOME: Partial<Record<Repo['applyStatus']['outcome'], string>> = {
  unchanged: 'Nothing was changed',
  unhealthy: 'Something did not come back',
  'needs-reboot': 'Waits for a restart',
  'put-back': 'Put back as it was',
  'not-put-back': 'Not put back completely',
}

function LastApply({ status: s }: { status: Repo['applyStatus'] }) {
  const bad = s.state === 'failed' || s.outcome === 'unhealthy' || s.outcome === 'not-put-back'
  const word =
    s.state === 'running'
      ? 'Running now'
      : (OUTCOME[s.outcome] ??
        (s.state === 'failed' ? 'Failed' : s.state === 'idle' ? 'None yet' : 'Went well'))
  const state: DotState = bad
    ? 'bad'
    : s.state === 'running'
      ? 'run'
      : s.state === 'idle'
        ? 'off'
        : s.outcome === 'needs-reboot'
          ? 'warn'
          : 'ok'
  const more = s.state === 'running' ? s.phase : s.error || s.note
  return (
    <span className="flex max-w-[22rem] flex-col items-end text-right">
      <StateWord state={state}>{word}</StateWord>
      <span className="text-note text-muted-foreground [overflow-wrap:anywhere]">
        {s.finishedAt !== '' && s.state !== 'running' && <Ago at={s.finishedAt} />}
        {more !== '' && s.outcome !== 'applied' && <span className="block">{more}</span>}
      </span>
    </span>
  )
}
