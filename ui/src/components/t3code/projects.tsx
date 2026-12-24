import { cn } from '../../lib/cn'
import { num } from '../../lib/format'
import { useShown } from '../../lib/shown'
import { setT3ProjectShownFn } from '../../server/t3code'
import { EMPTY, FOOT, LIST, MONO, NOTE, ROW, ROW_MAIN, ROW_N, ROW_SIDE } from '../tokens'
import { Switch } from '../ui/switch'
import { useAction } from '../use-action'
import { Board, Chip } from '../viz'
import { GAP_SUB, type ProjectRow, projectRows, type T3Facts } from './facts'

// The projects T3 Code can open a thread in, each with its switch.
//
// A switch is a site edit (site.json `modules.hiddenProjects.t3code`) and
// lands on the next Apply, like the Minecraft roster's: it writes the draft
// and rebuilds nothing. The host's sync then leaves a hidden workspace out
// and removes it from T3 while it holds no thread, archived ones included.

/** The projects T3 Code can open a thread in, with how many it holds. */
export function ProjectsBoard({ f }: { f: T3Facts }) {
  const rows = projectRows(f)
  const shown = rows.filter((r) => r.shown).length
  return (
    <Board
      title="Projects"
      span={12}
      aside={
        rows.length === 0 ? undefined : (
          <span className={NOTE}>
            {shown === rows.length ? num(rows.length) : `${num(shown)} of ${num(rows.length)}`}
          </span>
        )
      }
    >
      {rows.length === 0 ? (
        <p className={EMPTY}>
          {f.gap !== null
            ? `Nothing to show: ${GAP_SUB[f.gap]}.`
            : f.live?.reader === false
              ? 'The server answered, but the status helper could not sign in to list its projects.'
              : 'No projects yet. The first workspace cloned here becomes one.'}
        </p>
      ) : (
        <ul className={cn(LIST, 'm-0 list-none p-0')}>
          {rows.map((r) => (
            <ProjectLine key={r.root === '' ? r.title : r.root} r={r} />
          ))}
        </ul>
      )}
      <p className={FOOT}>
        Every workspace the control plane keeps is added to T3 Code automatically, unless its switch
        is off. The switches are kept in site.json (
        <span className={MONO}>modules.hiddenProjects.t3code</span>) and take effect on the next
        Apply: a hidden project is then removed from T3, but only while it holds no thread, archived
        ones included, so one with threads stays until they are deleted in T3. A project made by
        hand is left alone. The number is the threads each one holds.
      </p>
    </Board>
  )
}

function ProjectLine({ r }: { r: ProjectRow }) {
  const { run, busy, error } = useAction()
  const [shown, showShown] = useShown(r.shown, busy, error !== null)
  return (
    <li className={cn(ROW, error !== null && 'flex-wrap')}>
      <Switch
        aria-label={`Show ${r.title} in T3 Code`}
        checked={shown}
        disabled={busy || r.root === ''}
        onCheckedChange={(v) => {
          showShown(v)
          run(() => setT3ProjectShownFn({ data: { root: r.root, shown: v } }))
        }}
      />
      <span className={cn(ROW_MAIN, !shown && 'text-muted-foreground')} title={r.root}>
        {r.title}
        <span className="hidden truncate text-muted-foreground text-note max-rail:block">
          {r.threads === null ? 'Not in T3' : (r.repository ?? 'No repository')}
        </span>
      </span>
      {r.pending && (
        <Chip tone="info">
          {r.shown ? 'Shown at the next change' : 'Hidden at the next change'}
        </Chip>
      )}
      {!r.pending && r.kept && <Chip tone="warn">Hidden, still holds threads</Chip>}
      <span className={cn(ROW_SIDE, 'max-rail:hidden')}>
        {r.threads === null ? 'Not in T3' : (r.repository ?? 'No repository')}
      </span>
      <span className={cn(ROW_N, 'w-20 text-right')}>
        {r.threads === null
          ? ''
          : r.threads === 0
            ? 'No threads'
            : r.threads === 1
              ? '1 thread'
              : `${num(r.threads)} threads`}
      </span>
      {error !== null && <p className={cn(NOTE, 'm-0 w-full text-danger-ink')}>{error}</p>}
    </li>
  )
}
