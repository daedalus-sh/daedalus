import type { ReactNode } from 'react'
import type { SiteEdit, SiteFileView, SiteState } from '../../core/site'
import type { SiteDir } from '../../host/contract/domains/repo'
import type { GitIdentities, GitIdentity } from '../../host/contract/domains/site'
import { cn } from '../../lib/cn'
import { useShown } from '../../lib/shown'
import { setSiteCommit } from '../../server/site'
import { CELL_NAME, CELL_QUIET, TABLE, TABLE_HEAD, TABLE_ROW } from '../table'
import { Alert, AlertDescription, AlertTitle } from '../ui/alert'
import { Switch } from '../ui/switch'
import { useAction } from '../use-action'
import { Dot, type DotState, Section } from '../viz'
import { SettingRow } from './parts'
import { ERROR_NOTE, Mono, NOTE_SHOWN, Pending } from './shared'
import { SiteSelect } from './site-fields'

// `site/`: the one folder of the repository that Daedalus writes, and how what it writes is saved.

export function FirstWrite({ path }: { path: string }) {
  return (
    <Alert>
      <AlertTitle>Nothing is written down yet</AlertTitle>
      <AlertDescription>
        The first Apply writes what this home is
        {path !== '' && (
          <>
            {' '}
            to <Mono className="text-note">{path}</Mono>
          </>
        )}
        . It is written from what runs now, so it changes nothing.
      </AlertDescription>
    </Alert>
  )
}

/** File, what it holds, whether it is what would be written now, and how Git has it. */
const GRID =
  'grid grid-cols-[minmax(0,1fr)_minmax(0,1.3fr)_9.5rem_7.5rem] items-center gap-x-6 @max-[38rem]/table:grid-cols-[minmax(0,1fr)_auto]'
const WIDE = '@max-[38rem]/table:hidden'

const HOLDS: Record<SiteFileView['name'], string> = {
  'site.json': 'Address, mail, network, players',
  'apps.json': 'Your apps',
  'nodes.json': 'Your computers',
  'README.md': 'What these files are',
  'daedalus.json': 'Which Daedalus wrote them',
}

const GIT: Record<SiteFileView['status'], readonly [DotState | null, string]> = {
  clean: [null, 'Saved'],
  staged: ['run', 'Ready to save'],
  modified: ['run', 'Changed'],
  untracked: ['warn', 'Not known to it'],
  unversioned: ['off', 'Not in Git'],
  absent: ['off', 'Not written'],
}

export function SiteFiles({ dir, site }: { dir: SiteDir; site: SiteState | null }) {
  const names = Object.keys(dir.files) as SiteFileView['name'][]
  const files: (SiteFileView | { name: SiteFileView['name'] })[] =
    site?.files ?? names.map((name) => ({ name }))
  const differ = site?.files.filter((f) => f.current === false).map((f) => f.name) ?? []
  const says = [
    ...(site?.files.some((f) => f.status === 'untracked')
      ? [
          'Git does not know one of these, so a rebuild cannot see it. Daedalus always adds what it writes: something else put it there, or took it out again.',
        ]
      : []),
    ...(differ.length > 0
      ? [
          `${differ.join(', ')} ${differ.length === 1 ? 'is' : 'are'} not what would be written now: something changed since, or it was edited by hand. The next Apply writes it again.`,
        ]
      : []),
    ...(site?.files.find((f) => f.name === 'apps.json')?.status === 'absent'
      ? ['apps.json is first written by an Apply.']
      : []),
  ]
  return (
    <>
      <ul className={TABLE}>
        <li className={cn(GRID, TABLE_HEAD)}>
          <span>File</span>
          <span className={WIDE}>What it holds</span>
          <span className={WIDE}>Against now</span>
          <span className="text-right">In Git</span>
        </li>
        {files.map((f) => (
          <li key={f.name} className={cn(GRID, TABLE_ROW)}>
            <span className="min-w-0">
              <span className={cn(CELL_NAME, 'block')}>{f.name}</span>
              <span className="hidden text-note text-muted-foreground @max-[38rem]/table:block">
                {HOLDS[f.name]}
                {'current' in f && f.current === false && ', differs from now'}
              </span>
            </span>
            <span className={cn(CELL_QUIET, WIDE)}>{HOLDS[f.name]}</span>
            {'status' in f ? (
              <>
                <span className={cn(CELL_QUIET, WIDE)}>
                  {f.current === false ? (
                    <Told state="warn">Differs</Told>
                  ) : f.current === true ? (
                    'The same'
                  ) : (
                    'Not compared'
                  )}
                </span>
                <span className={cn(CELL_QUIET, 'text-right')}>
                  <Told state={GIT[f.status][0]}>{GIT[f.status][1]}</Told>
                </span>
              </>
            ) : (
              <>
                <Pending className={cn('w-16', WIDE)} />
                <Pending className="ml-auto w-12" />
              </>
            )}
          </li>
        ))}
      </ul>
      {says.map((s) => (
        <p key={s} className={cn(NOTE_SHOWN, 'mt-3')}>
          {s}
        </p>
      ))}
    </>
  )
}

/** The usual answer is plain; only another one has a dot. */
function Told({ state, children }: { state: DotState | null; children: string }) {
  return state === null ? (
    children
  ) : (
    <span className="inline-flex items-center gap-2 text-foreground">
      <Dot state={state} />
      {children}
    </span>
  )
}

/** Where the folder stands: only inside the repository can each change be saved to Git. */
function standing(dir: SiteDir): ReactNode {
  if (dir.toplevel === null)
    return 'This folder is not in Git. Daedalus writes the files and stops, so this disk has the only copy.'
  return (
    <>
      This folder is in another repository, <Mono className="text-note">{dir.toplevel}</Mono>. A
      rebuild of this home cannot see what is written there.
    </>
  )
}

export function Saving({
  dir,
  site,
  edit,
  git,
}: {
  dir: SiteDir
  site: SiteState | null
  edit: SiteEdit
  git: GitIdentities
}) {
  const { run, busy, error } = useAction()
  const [commit, show] = useShown(site?.commit ?? false, busy, error !== null)
  if (!dir.exists) return null
  const who = (id: GitIdentity) => ({ label: id.name, detail: id.email })
  return (
    <Section title="Saving" place="settings/files#Settings">
      {dir.toplevel === null || !dir.inThisRepo ? (
        <p className={NOTE_SHOWN}>{standing(dir)}</p>
      ) : (
        <div>
          <SettingRow
            name="Save each change to Git"
            note={
              error !== null ? (
                <span role="alert" className={ERROR_NOTE}>
                  {error}
                </span>
              ) : commit ? (
                'Every change is a commit of its own, sent to GitHub, so you can always go back.'
              ) : (
                'Changes are made ready and wait for you. Your next commit takes them along.'
              )
            }
          >
            <Switch
              aria-label="Save each change to Git"
              checked={commit}
              disabled={site === null || busy}
              onCheckedChange={(v) => {
                show(v)
                run(() => setSiteCommit({ data: v }))
              }}
            />
          </SettingRow>
          <SettingRow
            name="In the name of"
            note="Every commit Daedalus makes has this name. Who pressed the button is written inside it."
            wide
          >
            <SiteSelect
              edit={edit}
              field="commits.author"
              label="In the name of"
              groups={[
                {
                  label: 'Names',
                  options: [
                    { value: 'box', ...who(git.box) },
                    { value: 'operator', ...who(git.operator) },
                  ],
                },
              ]}
            />
          </SettingRow>
        </div>
      )}
    </Section>
  )
}
