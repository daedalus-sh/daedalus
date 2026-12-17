// The log boards every page shows: the controller's log viewer (search, a
// time range and a live tail, components/log-viewer.tsx), over the streams the
// applied configuration lists. Grafana stays one click away for what the
// viewer does not list and for free queries: the Search link opens its Logs
// Drilldown on the same stream.

import { type ReactNode, useState } from 'react'

import { cn } from '../lib/cn'
import type { Site } from '../lib/site'
import { useSite } from '../lib/site-context'
import { GHOST_BTN } from './apps/shared'
import { Segmented } from './controls'
import { LogViewer } from './log-viewer'
import { FOOT } from './tokens'
import { Button } from './ui/button'
import { Board } from './viz'

/* `LogDetails`' box. Stacked, they are a list of sibling streams — the rule
   between them is enough separation, so the gap above is dropped between
   neighbours. The range bar inside only needs the breathing room the summary
   does not provide. */
const SUBLOG = 'group mt-2 border-hairline border-t pt-3 [&+&]:mt-0 [&>summary+div]:mt-3'
const SUBLOG_SUMMARY = cn(
  'flex cursor-pointer list-none items-center gap-1.5 text-[0.78rem] text-muted-foreground transition-colors',
  'hover:text-foreground [&::-webkit-details-marker]:hidden',
  "before:text-[0.72rem] before:transition-transform before:duration-[0.12s] before:content-['▸']",
  'group-open:before:rotate-90',
)

/** The full Drilldown, for when you need search and live tail. */
function grafanaLogsFull(site: Site, source: LogSource, from = 'now-7d'): string {
  return (
    `${site.grafanaUrl}/a/grafana-lokiexplore-app/explore` +
    `?from=${from}&to=now&var-ds=loki-default` +
    `&var-filters=${encodeURIComponent(`${label(source)}|${op(source)}|${value(source)}`)}`
  )
}

/**
 * Which Loki stream to show.
 *
 * The three labels alloy puts on a journal line (nix/modules/logging).
 * `container` is the ordinary case: the podman container name. `stack` groups
 * several containers under one name (`fleet.logStacks`: `nextcloud`, `immich`,
 * `app-db`), and also covers streams with no container at all — `kernel`, and
 * `lemonade`, which a bridge pushes into Loki from another machine. `unit` is
 * a systemd unit: native services (`pihole-ftl.service`, `ddclient.service`)
 * and the oneshots around a stack. `units` is a family of units, a regex over
 * the same label: a templated unit logs each instance under its own name
 * (`notify-email@<unit>.service`, one per unit it reported on). `job` is a log
 * FILE a stack ships beside its journal (alloy `job` label: an agent's own
 * gateway/errors files). A union rather than optional fields, so a caller
 * cannot pass two and leave the query to guess.
 */
export type LogSource =
  | { container: string }
  | { stack: string }
  | { unit: string }
  | { units: string }
  | { job: string }

const label = (s: LogSource) =>
  'container' in s ? 'container' : 'stack' in s ? 'stack' : 'job' in s ? 'job' : 'unit'
const value = (s: LogSource) =>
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
const op = (s: LogSource) => ('units' in s ? '=~' : '=')

/** The ranges worth one click. */
const RANGES = [
  { value: 'now-1h', label: '1h' },
  { value: 'now-24h', label: '24h' },
  { value: 'now-7d', label: '7d' },
  { value: 'now-30d', label: '30d' },
] as const

type Range = (typeof RANGES)[number]['value']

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
  source: LogSource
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
  source: LogSource
  label: string
  /** Completes “<label> — …”, so it says what this thing IS to the tab. */
  role: string
  note: string
  /** Only when the panel heading should differ from `<label> logs`. */
  title?: string
}

/** A stable React key for a neighbour, whichever kind of source it is. */
function sourceKey(s: LogSource): string {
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
  source: LogSource
  title: string
  foot?: ReactNode
  neighbours?: readonly LogNeighbour[]
}) {
  return (
    <Board title="Logs" icon="logs" span={12}>
      <ServiceLogs source={source} title={title} foot={foot} />
      {neighbours.map((n) => (
        <LogDetails
          key={sourceKey(n.source)}
          summary={`${n.label} — ${n.role}`}
          source={n.source}
          title={n.title ?? `${n.label} logs`}
          foot={<p className={FOOT}>{n.note}</p>}
        />
      ))}
    </Board>
  )
}

export function ServiceLogs({
  source,
  title,
  /** A note under the lines. */
  foot,
}: {
  source: LogSource
  title: string
  foot?: ReactNode
}) {
  const site = useSite()
  // Seven days: most services here are quiet between restarts, and a short
  // default shows nothing for a healthy one.
  const [from, setFrom] = useState<Range>('now-7d')

  return (
    <div className="flex min-w-0 flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Segmented
          value={from}
          onChange={setFrom}
          label="Log range"
          className="max-[40rem]:min-h-10 max-[40rem]:[&_button]:min-h-9"
          options={RANGES.map((r) => ({ value: r.value, label: r.label }))}
        />
        <Button asChild variant="outline" size="sm" className={GHOST_BTN}>
          <a
            className="whitespace-nowrap"
            href={grafanaLogsFull(site, source, from)}
            target="_blank"
            rel="noreferrer"
          >
            Search ↗
          </a>
        </Button>
      </div>
      <LogViewer
        key={`${sourceKey(source)}-${from}`}
        source={source}
        window={from.slice(4)}
        title={title}
        foot={foot}
      />
    </div>
  )
}
