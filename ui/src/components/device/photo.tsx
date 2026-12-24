import type { NodePolicy } from '../../host/node-policy'
import { cn } from '../../lib/cn'
import { type Part, partById, partMatching, partsOfKind } from '../../lib/hardware/catalog'
import { OS_MARK } from '../machine-head'

// A device's picture: its photo when the catalog has one, else its system's mark or a drawing.

/** The photo of what the device says it is, or of the case chosen for it. */
export function photoOf(
  os: string,
  said: string | null | undefined,
  hardware: NodePolicy['hardware'],
  name?: string,
): Part['photo'] {
  // A Mac is asleep more than it is awake, and says its model only awake. macOS names it after one.
  const model =
    said ?? (os === 'macos' && /macbook[- ]pro/i.test(name ?? '') ? 'MacBook Pro' : null)
  const whole = partMatching('machine', model, hardware?.finish)?.photo
  if (whole != null) return whole
  // A Mac may say no more than "MacBook Pro", and one that never reported says nothing: the colour
  // chosen for it names the picture, black until one is.
  const chosen = hardware?.finish ?? (model === 'MacBook Pro' ? 'space-black' : null)
  if ((model == null || model === 'MacBook Pro') && chosen !== null)
    return partsOfKind('machine').find((p) => p.finish?.id === chosen)?.photo ?? null
  return os === 'windows' || os === 'linux' ? (partById(hardware?.case)?.photo ?? null) : null
}

export function DevicePhoto({
  os,
  model,
  name,
  hardware,
  asleep = false,
  className,
}: {
  os: string
  model?: string | null
  /** What it is called, which says what it is while it is asleep. */
  name?: string
  hardware?: NodePolicy['hardware']
  asleep?: boolean
  /** Its size: the picture fills it, uncropped. */
  className?: string
}) {
  const photo = photoOf(os, model, hardware, name)
  const dim = asleep && 'opacity-45 grayscale'
  if (photo !== null)
    return (
      <img
        src={photo.src}
        alt=""
        width={photo.width}
        height={photo.height}
        className={cn('object-contain', dim, className)}
      />
    )
  // A computer without one is its system's mark; a phone, a tablet and a watch have one shape each.
  const mark = os === 'macos' || os === 'windows' || os === 'linux' ? OS_MARK[os] : undefined
  if (mark !== undefined)
    return (
      <span className={cn('grid place-items-center', dim, className)}>
        <img
          src={mark.src}
          alt=""
          className={cn('size-[62%] object-contain', mark.invert && 'dark:invert')}
        />
      </span>
    )
  return <Drawing os={os} className={cn(dim, className)} />
}

const BODY = 'fill-[#1d1d1f] stroke-[#8a8a8e] dark:fill-[#2c2c2e]'
const GLASS = 'fill-[#48484a] dark:fill-[#0f0f10]'

/** Each drawing with no room around it, so that two stand as close as two photos. */
const FRAME: Record<string, string> = {
  watchos: '31 13 40 74',
  ios: '28 7 44 86',
  ipados: '17 8 66 84',
}

function Drawing({ os, className }: { os: string; className?: string }) {
  const shape =
    os === 'watchos' ? (
      <>
        <path d="M42 14h16l3 20H39zM39 66h22l-3 20H42z" className="fill-[#8a8a8e]" />
        <rect x="33" y="29" width="34" height="42" rx="11" strokeWidth="1" className={BODY} />
        <rect x="37" y="33" width="26" height="34" rx="7.5" className={GLASS} />
        <rect x="67" y="42" width="2.5" height="9" rx="1.2" className="fill-[#8a8a8e]" />
      </>
    ) : os === 'ios' ? (
      <>
        <rect x="29" y="8" width="42" height="84" rx="9" strokeWidth="1" className={BODY} />
        <rect x="31.5" y="10.5" width="37" height="79" rx="7" className={GLASS} />
        <rect x="43.5" y="14" width="13" height="3.6" rx="1.8" className="fill-[#1d1d1f]" />
      </>
    ) : os === 'ipados' ? (
      <>
        <rect x="18" y="9" width="64" height="82" rx="6" strokeWidth="1" className={BODY} />
        <rect x="22" y="13" width="56" height="74" rx="3" className={GLASS} />
      </>
    ) : (
      <>
        <rect x="28" y="10" width="44" height="80" rx="3.5" strokeWidth="1" className={BODY} />
        <rect x="32" y="22" width="36" height="58" rx="1.5" className={GLASS} />
        <circle cx="34" cy="16" r="1.6" className="fill-[#8a8a8e]" />
      </>
    )
  return (
    <svg
      viewBox={FRAME[os] ?? '26 8 48 84'}
      aria-hidden="true"
      className={cn('flex-none', className)}
    >
      {shape}
    </svg>
  )
}
