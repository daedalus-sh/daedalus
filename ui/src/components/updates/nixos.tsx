import { type ReactNode, useEffect, useState } from 'react'
import type { NixosRelease } from '../../core/settings/types'
import type { NixosFacts } from '../../host/contract/domains/site'
import { num } from '../../lib/format'
import { builtOn } from '../../lib/nixos'
import { dateOf } from '../../lib/updates'
import { fetchNixosRelease } from '../../server/updates'
import { Soon } from '../skeleton'
import { MONO } from '../tokens'
import { Dot, Facts } from '../viz'
import { Version } from './notes'

// NixOS: what this system was built from, how long that is looked after, and what its release brought.

export type NixosAnswer =
  | { state: 'asking' }
  | { state: 'failed'; reason: string }
  | { state: 'answered'; release: NixosRelease }

export function useNixosRelease(): NixosAnswer {
  const [live, setLive] = useState<NixosAnswer>({ state: 'asking' })
  useEffect(() => {
    let on = true
    fetchNixosRelease()
      .then((release) => {
        if (on) setLive({ state: 'answered', release })
      })
      .catch((e: unknown) => {
        if (on) setLive({ state: 'failed', reason: e instanceof Error ? e.message : '' })
      })
    return () => {
      on = false
    }
  }, [])
  return live
}

/** Until when this release gets fixes. */
export function supportSays(a: NixosAnswer): { says: ReactNode; late: boolean } {
  if (a.state === 'asking') return { says: <Soon />, late: false }
  const s = a.state === 'answered' ? a.release.support : null
  if (s === null) return { says: 'Not known now', late: false }
  if (s.state === 'ended') return { says: `No fixes since ${dateOf(s.eol)}`, late: true }
  return { says: `Fixes until ${dateOf(s.eol)}`, late: s.state === 'ending' }
}

export function NixosAbout({ facts, answer }: { facts: NixosFacts; answer: NixosAnswer }) {
  const r = answer.state === 'answered' ? answer.release : null
  const built = builtOn(facts.version)
  const support = supportSays(answer)
  const latest = r?.latest ?? null
  const newer = latest !== null && latest.cycle !== facts.release ? latest : null
  return (
    <div className="flex flex-col gap-6">
      <Facts
        list
        rows={[
          { k: 'Release', v: `${facts.release} ${facts.codeName}`.trim() },
          {
            k: 'Looked after',
            v: (
              <span className="inline-flex items-center gap-2">
                {support.late && <Dot state="warn" />}
                {support.says}
              </span>
            ),
          },
          {
            k: 'Newest release',
            v:
              r === null ? (
                answer.state === 'asking' ? (
                  <Soon />
                ) : (
                  'Not known now'
                )
              ) : latest === null ? (
                'Not known now'
              ) : newer === null ? (
                'This one'
              ) : (
                `${newer.cycle} ${newer.codename}, out ${dateOf(newer.releaseDate)}${r.latestSupport == null ? '' : `, fixes until ${dateOf(r.latestSupport.eol)}`}`
              ),
          },
          { k: 'Kernel', v: facts.kernel },
          {
            k: 'Built from',
            v:
              facts.revision === null ? (
                'Not a commit'
              ) : (
                <span>
                  <a
                    className={MONO}
                    href={`https://github.com/NixOS/nixpkgs/commit/${facts.revision}`}
                    target="_blank"
                    rel="noreferrer"
                  >
                    {facts.revision.slice(0, 7)}
                  </a>
                  {built !== null && ` of ${dateOf(built)}`}
                </span>
              ),
          },
          {
            k: 'Newer changes',
            v:
              answer.state === 'asking' ? (
                <Soon />
              ) : r === null || r.channel.newer === null ? (
                'Not known now'
              ) : r.channel.newer === 0 ? (
                'None'
              ) : (
                `${num(r.channel.newer)}${r.channel.head === null ? '' : `, the last ${dateOf(r.channel.head.date)}`}`
              ),
          },
          ...(r === null
            ? []
            : [{ k: 'Follows', v: <span className={MONO}>{r.channel.branch}</span> }]),
          { k: 'First installed as', v: facts.stateVersion },
        ]}
      />
      {answer.state === 'failed' && (
        <p className="m-0 text-body text-muted-foreground">
          {`Where this release stands could not be read. ${answer.reason}`}
        </p>
      )}
      {r !== null && r.support?.state === 'ended' && newer !== null && (
        <p className="m-0 text-body">
          {`${facts.release} gets no fixes any more. Moving to ${newer.cycle} is a change in the setup; read what it breaks below first.`}
        </p>
      )}
      {r?.notes.map((n) => (
        <Version key={n.version} r={n} mine={n.version === facts.release} />
      ))}
      {r !== null && r.note !== null && (
        <p className="m-0 text-muted-foreground text-ui">{`${r.note}.`}</p>
      )}
    </div>
  )
}
