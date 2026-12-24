import type { NodePolicy } from '../../host/node-policy'
import { cn } from '../../lib/cn'
import type { Photo } from '../../lib/hardware/catalog'
import type { Parts } from '../../lib/hardware/parts'
import { PartDrawing } from '../hardware/drawing'
import { useParts } from '../hardware/use-parts'
import { OS_MARK } from '../machine-head'

// A device's picture: its photo when there is one, else a drawing of it, else its system's mark.

const PC = (os: string) => os === 'windows' || os === 'linux'

/** Whether a Mac folds: by what it says it is, or by what macOS named it after. Null is not known. */
function folds(parts: Parts, model: string | null | undefined, name: string): boolean | null {
  const called = parts.matching('machine', model)?.name ?? model ?? ''
  if (/mac/i.test(called)) return /macbook/i.test(called)
  return /macbook/i.test(name) ? true : /imac|mac (mini|studio|pro)/i.test(name) ? false : null
}

/** The photo of what the device says it is, or of the case chosen for it. */
export function photoOf(
  parts: Parts,
  os: string,
  model: string | null | undefined,
  hardware: NodePolicy['hardware'],
  name = '',
): Photo | null {
  const whole = parts.matching('machine', model, hardware?.finish)
  if (whole !== null) return whole.photo
  if (PC(os)) return parts.byId(hardware?.case)?.photo ?? null
  // A Mac older than its first report says nothing of itself: macOS names it after what it is.
  if (os === 'macos' && model == null && /macbook[- ]pro/i.test(name))
    return parts.matching('machine', 'Mac15,7', hardware?.finish)?.photo ?? null
  return null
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
  const parts = useParts()
  const photo = photoOf(parts, os, model, hardware, name)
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
  const bends = os === 'macos' ? folds(parts, model, name ?? '') : null
  const chosen = PC(os) && hardware?.case !== undefined
  // Nobody said what it looks like: its system's mark says more than a drawing.
  const mark = (os === 'macos' && bends === null) || (PC(os) && !chosen) ? OS_MARK[os] : undefined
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
  return (
    <PartDrawing
      kind={chosen ? 'case' : 'machine'}
      os={os}
      folds={bends !== false}
      className={cn(dim, className)}
    />
  )
}

/** The server's own: its case, as it was chosen on its page. */
export function ServerPhoto({ className }: { className?: string }) {
  const parts = useParts()
  const box = parts.server('case')
  // Until the answer its place is kept.
  if (!parts.known) return <span className={className} />
  return <DevicePhoto os="linux" hardware={{ case: box?.id ?? '' }} className={className ?? ''} />
}
