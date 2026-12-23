// What is under the builds: the daemon, its store, its guards and its units.

import { bytes, num } from '../../lib/format'
import { Ago } from '../ago'
import { PANEL_TITLE } from '../parts'
import { Dot, Facts, Progress } from '../viz'
import type { Builder } from './builder'

type Machinery = Builder['machinery']
type BuilderUnit = NonNullable<Machinery['facts']>['units'][number]

const MISSING: Record<NonNullable<Machinery['missing']>, string> = {
  absent: 'The builder never reported.',
  broken: 'What the builder reported could not be read.',
  stale: 'The builder stopped reporting.',
}

const yes = (v: boolean | null, ok: string, bad: string) => (
  <span className="inline-flex items-center gap-2">
    <Dot state={v === null ? 'off' : v ? 'ok' : 'bad'} />
    {v === null ? 'Not known' : v ? ok : bad}
  </span>
)

const isBad = (u: BuilderUnit) =>
  u.active === 'failed' || (u.result !== null && u.result !== 'success')

const nowOf = (u: BuilderUnit): string =>
  isBad(u)
    ? 'Failed'
    : u.active === 'active'
      ? 'Running'
      : u.active === 'activating' || u.active === 'reloading'
        ? 'Starting'
        : 'Waits'

export function Machinery({ m }: { m: Machinery }) {
  const f = m.facts
  if (f === null || m.missing !== null)
    return (
      <p className="m-0 text-muted-foreground text-ui">
        {MISSING[m.missing ?? 'absent']} Nothing here is known until it does.
      </p>
    )
  const quota = f.storage.quotaBytes
  const used = f.storage.usedBytes
  return (
    <>
      <Facts
        list
        rows={[
          { k: 'BuildKit', v: yes(f.buildkit.reachable, 'Answers', 'Does not answer') },
          { k: 'Kept to build faster', v: bytes(f.buildkit.cacheBytes) },
          { k: 'Of that, can be freed', v: bytes(f.buildkit.reclaimableBytes) },
          {
            k: 'Where it builds',
            v: yes(f.storage.mounted, f.storage.dataset, `${f.storage.dataset}, not there`),
          },
          { k: 'Closed off from home', v: yes(f.fence.loaded, 'Yes', 'No, the rules are missing') },
          {
            k: 'May store images',
            v: yes(f.credential.wellFormed, 'Yes', 'No, its password is refused'),
          },
          ...(m.generatedAt === null
            ? []
            : [{ k: 'Read', v: <Ago key="at" at={m.generatedAt} /> }]),
        ]}
      />
      {quota !== null && used !== null && (
        <section>
          <h3 className={PANEL_TITLE}>Its store</h3>
          <div className="mt-3 flex flex-col gap-2">
            <Progress pct={(used / quota) * 100} tone={used / quota > 0.85 ? 'warn' : 'accent'} />
            <span className="text-muted-foreground text-ui tabular-nums">
              {`${bytes(used)} of ${bytes(quota)}`}
            </span>
          </div>
        </section>
      )}
      <section>
        <h3 className={PANEL_TITLE}>{`Its ${num(f.units.length)} units`}</h3>
        <ul className="m-0 mt-2 list-none p-0">
          {f.units.map((u) => (
            <li
              key={u.unit}
              className="flex min-h-11 items-center justify-between gap-4 border-border border-b py-2 text-ui last:border-b-0"
            >
              <span className="min-w-0">
                <span className="block font-mono text-note [overflow-wrap:anywhere]">{u.unit}</span>
                {u.lastExitAt !== null && (
                  <span className="block text-muted-foreground text-note">
                    last ran <Ago at={u.lastExitAt} />
                  </span>
                )}
              </span>
              <span
                className="inline-flex flex-none items-center gap-2"
                title={`${u.active}${u.sub === '' ? '' : `, ${u.sub}`}`}
              >
                <Dot state={isBad(u) ? 'bad' : u.active === 'active' ? 'ok' : 'off'} />
                {nowOf(u)}
              </span>
            </li>
          ))}
        </ul>
      </section>
    </>
  )
}
