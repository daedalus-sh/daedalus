// The log boards a page shows, over the one reader of the log (components/log/).

import { type ReactNode, useState } from 'react'
import { cn } from '../lib/cn'
import type { Stream } from '../lib/log-source'
import { LiveToggle, LogMenu } from './log/menu'
import { LogView, type Look } from './log/view'
import { LogPart, useFolds } from './parts'
import { In, usePart } from './service/parts'
import { FOOT } from './tokens'
import { Board } from './viz'

/* `LogDetails`' box. Stacked, they are a list of sibling streams — the rule
   between them is enough separation, so the gap above is dropped between
   neighbours. The range bar inside only needs the breathing room the summary
   does not provide. */
const SUBLOG = 'group mt-2 border-hairline border-t pt-3 [&+&]:mt-0 [&>summary+div]:mt-3'
const SUBLOG_SUMMARY = cn(
  'flex cursor-pointer list-none items-center gap-1.5 text-note text-muted-foreground transition-colors',
  'hover:text-foreground [&::-webkit-details-marker]:hidden',
  "before:text-note before:transition-transform before:duration-[0.12s] before:content-['▸']",
  'group-open:before:rotate-90',
)

const label = (s: Stream) =>
  'container' in s ? 'container' : 'stack' in s ? 'stack' : 'job' in s ? 'job' : 'unit'
const value = (s: Stream) =>
  'container' in s
    ? s.container
    : 'stack' in s
      ? s.stack
      : 'job' in s
        ? s.job
        : 'units' in s
          ? s.units
          : s.unit
/** Equality for one stream, a regex match for a family of them. */
const op = (s: Stream) => ('units' in s ? '=~' : '=')

/**
 * A second log stream, folded away until it is wanted.
 *
 * For the streams standing NEXT to a service — the bridge shipping its lines,
 * the oneshot that renders its config. They belong on the page (the day the
 * main panel goes quiet, one of these is why) and they do not belong open (on
 * every other day they are noise under the log you came for). `LogBoard`
 * renders one per neighbour; the IdP page uses it directly.
 *
 * Mounted on first open, not hidden: closing unmounts the panel so a live
 * tail releases its reader immediately.
 */
export function LogDetails({
  summary,
  source,
  title,
  foot,
}: {
  summary: ReactNode
  source: Stream
  title: string
  foot?: ReactNode
}) {
  const [seen, setSeen] = useState(false)

  return (
    <details
      className={SUBLOG}
      onToggle={(e) => {
        setSeen(e.currentTarget.open)
      }}
    >
      <summary className={SUBLOG_SUMMARY}>{summary}</summary>
      {seen && <ServiceLogs source={source} title={title} foot={foot} />}
    </details>
  )
}

/**
 * A log stream standing beside the tab's subject, with no page of its own.
 *
 * The light kind of neighbour: something whose only question is "what did it
 * say". flaresolverr solving a challenge for an indexer, subgen transcribing
 * an episode, the snapshot behind a version number — each is a plausible
 * answer to "it failed and its own log only blamed its upstream", and none is
 * worth a tab.
 *
 * What does NOT belong here is a container everybody shares. `pg` is behind
 * Nextcloud, Immich, the *arrs and every app on the platform; a container that
 * is everyone's neighbour is nobody's.
 */
export type LogNeighbour = {
  /**
   * A container, a systemd unit, or a stack.
   *
   * Not just a container name: some of what a page depends on is a oneshot,
   * and the version snapshot behind the media pages' channel-pinned versions
   * (`VERSION_SNAPSHOT`) is exactly that. A neighbour is defined by "you would come looking here when
   * the panel above went wrong", which has nothing to do with whether the
   * thing happens to be a container.
   */
  source: Stream
  label: string
  /** Completes “<label> — …”, so it says what this thing IS to the tab. */
  role: string
  note: string
  /** Only when the panel heading should differ from `<label> logs`. */
  title?: string
}

/** A stable React key for a neighbour, whichever kind of source it is. */
function sourceKey(s: Stream): string {
  return `${label(s)}${op(s)}${value(s)}`
}

/**
 * The logs board: the service's own stream, and its neighbours' underneath.
 *
 * One component rather than a `<Board>` per page because the argument is the
 * same everywhere — the subject's log is open, everything adjacent to it is one
 * disclosure away — and a page that made a different call about that would be a
 * page you have to learn separately.
 */
export function LogBoard({
  source,
  title,
  foot,
  neighbours = [],
}: {
  source: Stream
  title: string
  foot?: ReactNode
  neighbours?: readonly LogNeighbour[]
}) {
  const part = usePart()
  if (useFolds())
    return (
      <>
        <LogPart main source={source} name="Logs" what={title} />
        {neighbours.map((n) => (
          <LogPart
            key={sourceKey(n.source)}
            source={n.source}
            name={n.label}
            what={
              <span title={n.note}>{`${n.role.charAt(0).toUpperCase()}${n.role.slice(1)}`}</span>
            }
          />
        ))}
      </>
    )
  const lines = (
    <>
      <ServiceLogs source={source} title={title} foot={foot} />
      {neighbours.map((n) => (
        <LogDetails
          key={sourceKey(n.source)}
          summary={`${n.label}: ${n.role}`}
          source={n.source}
          title={n.title ?? `${n.label} logs`}
          foot={<p className={FOOT}>{n.note}</p>}
        />
      ))}
    </>
  )
  // On the Logs page the page's own title says it.
  if (part === 'logs') return <div className="col-span-12 flex min-w-0 flex-col gap-3">{lines}</div>
  return (
    <In part="logs">
      <Board title="Logs" span={12}>
        {lines}
      </Board>
    </In>
  )
}

/** A log inside a page: how much over the time, and its lines. */
export function ServiceLogs({
  source,
  title,
  foot,
}: {
  source: Stream
  title: string
  /** A note under the lines. */
  foot?: ReactNode
}) {
  // A day: most services here are quiet between restarts, and an hour of a healthy one is empty.
  const [look, setLook] = useState<Look>({ range: '24h', find: '', levels: [], between: null })
  const [live, setLive] = useState(false)
  return (
    <section aria-label={title} className="flex min-w-0 flex-col gap-3">
      <LogView
        source={source}
        look={look}
        onLook={(more) => setLook((was) => ({ ...was, ...more }))}
        live={live}
        onLive={setLive}
        tools={
          <>
            <LiveToggle live={live} onLive={setLive} />
            <LogMenu source={source} look={look} />
          </>
        }
      />
      {foot}
    </section>
  )
}
