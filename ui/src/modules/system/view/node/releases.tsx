import type { ReactNode } from 'react'
import { Ago } from '../../../../components/ago'
import { Fold } from '../../../../components/device/kit'
import { OutIcon } from '../../../../components/out-icon'
import type { MacRelease } from '../../../../lib/dashboard/macos-releases'
import { num } from '../../../../lib/format'

const SHOW_SECTIONS = 6
const SHOW_ITEMS = 2

/** What a release row reads, whichever of Apple's systems the release is for. */
type AppleRelease = Pick<
  MacRelease,
  'version' | 'build' | 'date' | 'cves' | 'notes' | 'notesUrl' | 'securityUrl'
>

/** How much of a release is about safety: the reason to install it. */
const holes = (n: number | null): string | null =>
  n === null
    ? null
    : n === 0
      ? 'closes no security hole'
      : `closes ${num(n)} security ${n === 1 ? 'hole' : 'holes'}`

/**
 * One release Apple has shipped past the running one, for a Mac, a phone, a tablet or a watch.
 * `label` names the system ("macOS Tahoe", "iOS"); `bare` is what to say where Apple published no notes.
 */
export function ReleaseRow({
  r,
  label,
  major = false,
  bare,
}: {
  r: AppleRelease
  label: string
  /** The next one, not a step of this one. */
  major?: boolean
  bare: string | null
}) {
  const sections = r.notes.slice(0, SHOW_SECTIONS)
  const more = r.notes.length - sections.length
  return (
    <li className="min-w-0 border-border border-b py-3 [overflow-wrap:anywhere] first:pt-0 last:border-b-0 last:pb-0">
      <div className="flex flex-wrap items-baseline justify-between gap-x-6 gap-y-0.5">
        <b className="text-body font-semibold">
          {label} {r.version}
        </b>
        {r.date !== null && (
          <span className="text-body text-muted-foreground">
            <Ago at={r.date} />
          </span>
        )}
      </div>
      <p className="m-0 text-ui text-muted-foreground">
        {[
          major ? 'The next one' : null,
          holes(r.cves),
          r.build === null ? null : `build ${r.build}`,
          sections.length === 0 ? (bare ?? 'Apple wrote no notes for it') : null,
        ]
          .filter((x) => x !== null)
          .join(', ')
          .replace(/^./, (x) => x.toUpperCase())}
      </p>
      <div className="flex flex-wrap items-center gap-x-5 text-ui">
        {r.notesUrl !== null && (
          <a
            href={r.notesUrl}
            target="_blank"
            rel="noreferrer"
            className="inline-flex min-h-8 items-center gap-1 rounded-md max-rail:min-h-11"
          >
            Its notes <OutIcon />
          </a>
        )}
        {r.securityUrl !== null && (
          <a
            href={r.securityUrl}
            target="_blank"
            rel="noreferrer"
            className="inline-flex min-h-8 items-center gap-1 rounded-md max-rail:min-h-11"
          >
            What it closes <OutIcon />
          </a>
        )}
      </div>
      {sections.length > 0 && (
        <Fold title="What changed">
          {sections.map((s) => (
            <p key={`${s.area}/${s.kind}`} className="m-0 mt-1.5 text-muted-foreground">
              <span className="font-semibold text-foreground">
                {s.area}
                {s.kind !== 'Notes' && `, ${s.kind.toLowerCase()}`}:
              </span>{' '}
              {s.items.slice(0, SHOW_ITEMS).join(' ')}
              {s.items.length > SHOW_ITEMS && ` And ${num(s.items.length - SHOW_ITEMS)} more.`}
            </p>
          ))}
          {more > 0 && (
            <p className="m-0 mt-1.5 text-muted-foreground">
              And {num(more)} more {more === 1 ? 'part' : 'parts'} in its notes.
            </p>
          )}
        </Fold>
      )}
    </li>
  )
}

export const ReleaseList = ({ children }: { children: ReactNode }) => (
  <ul className="m-0 list-none p-0">{children}</ul>
)
