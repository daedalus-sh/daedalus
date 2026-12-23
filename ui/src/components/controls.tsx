import { RefreshCwIcon } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { client } from '../lib/client'
import { useLink } from '../lib/client/link'
import { cn } from '../lib/cn'
import { bytes } from '../lib/format'
import type { Tone } from '../lib/tone'
import { useEdges } from './edges'
import { SEGMENT_ITEM, SEGMENT_ITEM_ON, SEGMENT_TRACK } from './tokens'
import { Button } from './ui/button'
import { Dot, type DotState } from './viz'

export type AppState = 'running' | 'attention' | 'stopped' | 'unknown'

const STATE_DOT: Record<AppState, DotState> = {
  running: 'ok',
  attention: 'bad',
  stopped: 'off',
  unknown: 'off',
}

export function StateDot({
  state,
  label = state,
  title = label,
}: {
  state: AppState
  /** What the dot reads as; the state name unless the caller knows better. */
  label?: string
  /** The explanation on hover; the label unless there is more to say. */
  title?: string
}) {
  return <Dot state={STATE_DOT[state]} label={label} title={title} />
}

/** How long after each miss an icon is asked for again. */
const ICON_AGAIN = [12_000, 30_000]

/**
 * An app's own icon, or a monogram when it does not serve one.
 *
 * `hasIcon` says so where it is known; elsewhere the picture is asked for, and the monogram stands in
 * for one that does not come.
 */
export function AppIcon({
  name,
  hasIcon,
  size = 22,
}: {
  name: string
  hasIcon: boolean
  size?: number
}) {
  // Asked for again when the server is back, and twice more after a miss:
  // just after a restart the server cannot read the apps' icons yet.
  const { returns } = useLink()
  const [none, setNone] = useState(-1)
  const [again, setAgain] = useState(0)
  const missing = hasIcon && none === returns
  useEffect(() => {
    const wait = ICON_AGAIN[again]
    if (!missing || wait === undefined) return
    const timer = setTimeout(() => {
      setAgain(again + 1)
      setNone(-1)
    }, wait)
    return () => clearTimeout(timer)
  }, [missing, again])
  if (!hasIcon || missing) {
    return (
      <span
        className="grid flex-none place-items-center rounded-[23%] bg-lifted font-bold text-muted-foreground"
        style={{ width: size, height: size, fontSize: size * 0.46 }}
        aria-hidden="true"
      >
        {name.slice(0, 1).toUpperCase()}
      </span>
    )
  }
  return (
    // `contain` rather than `cover` so a non-square icon is shown whole instead
    // of cropped — these are logos, and a cropped logo is a different logo.
    <img
      className="block flex-none rounded-[23%] object-contain"
      src={client.picture(`app-icon/${encodeURIComponent(name)}`)}
      alt=""
      width={size}
      height={size}
      loading="lazy"
      decoding="async"
      onError={() => setNone(returns)}
    />
  )
}

const STATE_WORD: Record<AppState, string> = {
  running: 'Running',
  attention: 'Needs attention',
  stopped: 'Stopped',
  unknown: 'Not known',
}

/** A state in words, with its dot. */
export function StatePill({ state }: { state: AppState }) {
  return (
    <span className="inline-flex items-center gap-2 whitespace-nowrap text-ui text-muted-foreground">
      <Dot state={STATE_DOT[state]} />
      {STATE_WORD[state]}
    </span>
  )
}

export function Bytes({ value }: { value: number | null }) {
  return <>{bytes(value)}</>
}

/**
 * Ask a memoized upstream again.
 *
 * Two reads behind /apps/new are cached server-side — the repository listing
 * and a repo's preflight — which is what keeps a keystroke-hot form off
 * GitHub's hourly budget, and is also why a repo created a minute ago stays
 * invisible until the TTL lapses. This is the way past that, so the in-flight
 * state has to show: a refresh that looks like nothing happened is a refresh
 * pressed twice.
 */
export function RefreshButton({
  busy,
  label,
  onClick,
}: {
  busy: boolean
  label: string
  onClick: () => void
}) {
  return (
    <Button
      type="button"
      variant="ghost"
      size="icon-sm"
      className={cn(
        'flex-none text-muted-foreground disabled:cursor-default disabled:opacity-100',
        '[h2>&]:ml-auto [h2>&]:self-center',
      )}
      title={label}
      aria-label={label}
      aria-busy={busy}
      disabled={busy}
      onClick={onClick}
    >
      {/* The glyph spins, not the button: rotating the button would carry its
          hover fill and focus ring around with it. Reduced motion keeps the
          disabled state, which is the part that says "in flight". */}
      <RefreshCwIcon
        className={
          busy ? 'animate-spin [animation-duration:0.9s] motion-reduce:animate-none' : undefined
        }
      />
    </Button>
  )
}

// One choice among a few, so the group is a radiogroup to assistive tech.
// The options stay plain <button>s, each tabbable on its own — the roving
// tabindex and arrow keys of a native radio group are not rebuilt here,
// because Tab reaching every option is more presses, not wrong.
export function Segmented<T extends string>({
  value,
  onChange,
  options,
  disabled,
  label,
  className,
}: {
  value: T
  onChange: (v: T) => void
  /** Names the group for assistive tech — most of these pickers have no
      visible label element to point at. */
  label?: string
  // Per-option `disabled` + `reason` exist so a choice the platform would
  // reject can be greyed out with an explanation, instead of being accepted,
  // written to the database and then failing at Apply with a build error.
  //
  // `dot` marks an option whose own subject is not well.
  options: {
    value: T
    label: string
    dot?: Tone | null
    /** A tally beside the label: the filter IS the count. */
    count?: number
    disabled?: boolean
    reason?: string
  }[]
  disabled?: boolean
  /** Extra classes on the track (a toolbar sets its height). */
  className?: string
}) {
  const track = useRef<HTMLDivElement>(null)
  const edges = useEdges(track, `[data-value="${value}"]`)
  return (
    <div
      ref={track}
      role="radiogroup"
      aria-label={label}
      onScroll={edges.onScroll}
      className={cn(
        SEGMENT_TRACK,
        'relative overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden',
        edges.className,
        className,
      )}
    >
      {options.map((o) => (
        // biome-ignore lint/a11y/useSemanticElements: a native <input type="radio"> would trade the button markup for a hidden-input-plus-label rebuild; the role carries the same semantics on the element that already looks and acts the part.
        <button
          key={o.value}
          type="button"
          role="radio"
          data-value={o.value}
          aria-checked={o.value === value}
          disabled={disabled ?? o.disabled}
          aria-disabled={(disabled ?? o.disabled) === true ? true : undefined}
          title={o.reason}
          className={cn(
            SEGMENT_ITEM,
            o.value === value && SEGMENT_ITEM_ON,
            (disabled ?? o.disabled) === true &&
              'cursor-not-allowed opacity-55 hover:bg-transparent hover:text-muted-foreground',
          )}
          onClick={() => {
            onChange(o.value)
          }}
        >
          {(o.dot === 'bad' || o.dot === 'warn') && <Dot state={o.dot} />}
          {o.label}
          {o.count !== undefined && (
            <span className="text-muted-foreground tabular-nums font-normal">{o.count}</span>
          )}
        </button>
      ))}
    </div>
  )
}
