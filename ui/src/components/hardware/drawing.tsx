import type { ReactNode } from 'react'
import { cn } from '../../lib/cn'
import type { PartKind } from '../../lib/hardware/catalog'

// A part nobody has a picture of: the outline of its kind, all in one line and one weight. A phone, a
// tablet and a watch have one shape each, so theirs are drawn as they are.

export type Shape = {
  /** A disk with a plate that turns, or a stick. */
  turns?: boolean
  /** What a whole machine runs. */
  os?: string
  /** A whole machine that folds, or a box. */
  folds?: boolean
}

const BLADES = [0, 1, 2, 3, 4, 5, 6].map((n) => (n * 360) / 7)

/** A fan: its ring, its middle and what turns between them. */
const Fan = ({ x, y, r }: { x: number; y: number; r: number }) => (
  <>
    <circle cx={x} cy={y} r={r} />
    <circle cx={x} cy={y} r={r * 0.26} />
    {BLADES.map((a) => (
      <path
        key={a}
        d={`M${String(x)} ${String(y - r * 0.26)}q${String(r * 0.42)} ${String(-r * 0.2)} ${String(r * 0.3)} ${String(-r * 0.62)}`}
        transform={`rotate(${String(a)} ${String(x)} ${String(y)})`}
        strokeLinecap="round"
      />
    ))}
  </>
)

/** The pins along the four sides of a chip. */
const PINS = [30, 40, 50, 60, 70]
  .map((n) => `M${String(n)} 1v9M${String(n)} 90v9M1 ${String(n)}h9M90 ${String(n)}h9`)
  .join('')

const BODY = 'fill-raised'

const OUTLINES: Record<Exclude<PartKind, 'disk' | 'machine'>, { box: string; draw: ReactNode }> = {
  case: {
    box: '0 0 70 100',
    draw: (
      <>
        <rect x="1" y="1" width="68" height="98" rx="6" className={BODY} />
        <rect x="9" y="10" width="37" height="80" rx="3" />
        <circle cx="58" cy="15" r="4" />
        <path d="M54 62h8M54 70h8M54 78h8M54 86h8" strokeLinecap="round" />
      </>
    ),
  },
  cooler: {
    box: '0 0 100 100',
    draw: (
      <>
        <rect x="1" y="1" width="98" height="98" rx="10" className={BODY} />
        <Fan x={50} y={50} r={41} />
        {[10, 90].flatMap((x) =>
          [10, 90].map((y) => <circle key={x * y + y} cx={x} cy={y} r="3" />),
        )}
      </>
    ),
  },
  psu: {
    box: '0 0 120 84',
    draw: (
      <>
        <rect x="1" y="1" width="118" height="82" rx="6" className={BODY} />
        <Fan x={44} y={42} r={32} />
        <rect x="88" y="16" width="20" height="22" rx="3" />
        <path d="M94 24v6M102 24v6" strokeLinecap="round" />
        <rect x="90" y="52" width="16" height="12" rx="2" />
      </>
    ),
  },
  board: {
    box: '0 0 84 100',
    draw: (
      <>
        <rect x="1" y="1" width="82" height="98" rx="5" className={BODY} />
        <rect x="22" y="14" width="28" height="28" rx="3" />
        <rect x="29" y="21" width="14" height="14" rx="1.5" />
        <path d="M61 11v36M68 11v36M75 11v36M12 62h48M12 74h48M12 86h30" strokeLinecap="round" />
        <rect x="6" y="10" width="9" height="30" rx="2" />
        <rect x="67" y="62" width="10" height="26" rx="2" />
      </>
    ),
  },
  cpu: {
    box: '0 0 100 100',
    draw: (
      <>
        <path d={PINS} strokeLinecap="round" />
        <rect x="10" y="10" width="80" height="80" rx="8" className={BODY} />
        <rect x="24" y="24" width="52" height="52" rx="5" />
        <circle cx="19" cy="81" r="2.5" />
      </>
    ),
  },
  gpu: {
    box: '0 0 150 74',
    draw: (
      <>
        <path d="M1 1v72M1 9h7" strokeLinecap="round" />
        <rect x="8" y="5" width="141" height="56" rx="7" className={BODY} />
        <Fan x={43} y={33} r={21} />
        <Fan x={93} y={33} r={21} />
        <path d="M126 20h12M126 29h12M126 38h12M126 47h12" strokeLinecap="round" />
        <path d="M34 61v8h58v-8" />
      </>
    ),
  },
  memory: {
    box: '0 0 160 46',
    draw: (
      <>
        <path
          d="M6 1h148a5 5 0 0 1 5 5v34a5 5 0 0 1-5 5H88a4 4 0 0 0-8 0H6a5 5 0 0 1-5-5V6a5 5 0 0 1 5-5z"
          className={BODY}
        />
        {[12, 34, 56, 88, 110, 132].map((x) => (
          <rect key={x} x={x} y="9" width="16" height="18" rx="2" />
        ))}
        <path d="M12 36h58M98 36h50" strokeDasharray="2 4" />
      </>
    ),
  },
}

const PLATE = (
  <>
    <rect x="1" y="1" width="68" height="98" rx="6" className={BODY} />
    <circle cx="35" cy="39" r="27" />
    <circle cx="35" cy="39" r="7" />
    <path d="M56 86 37 47" strokeLinecap="round" />
    <circle cx="56" cy="86" r="5" className={BODY} />
  </>
)
const STICK = (
  <>
    <path
      d="M7 1h116a6 6 0 0 1 6 6v8a5 5 0 0 0 0 10v8a6 6 0 0 1-6 6H7a6 6 0 0 1-6-6V7a6 6 0 0 1 6-6z"
      className={BODY}
    />
    <rect x="18" y="10" width="24" height="20" rx="2" />
    <rect x="50" y="10" width="28" height="20" rx="2" />
    <rect x="86" y="10" width="28" height="20" rx="2" />
    <path d="M8 8v24" />
  </>
)
const LAPTOP = (
  <>
    <rect x="18" y="1" width="114" height="76" rx="7" className={BODY} />
    <rect x="25" y="8" width="100" height="62" rx="2" />
    <path d="M1 79h148v2a8 8 0 0 1-8 8H9a8 8 0 0 1-8-8z" className={BODY} />
    <path d="M62 79a4 4 0 0 0 4 4h18a4 4 0 0 0 4-4" />
  </>
)
const DESKTOP = (
  <>
    <rect x="1" y="1" width="118" height="58" rx="13" className={BODY} />
    <path d="M18 43h16M42 43h8" strokeLinecap="round" />
    <circle cx="101" cy="43" r="2.5" />
  </>
)

function outlineOf(kind: PartKind, s: Shape): { box: string; draw: ReactNode } {
  if (kind === 'disk')
    return s.turns === true
      ? { box: '0 0 70 100', draw: PLATE }
      : { box: '0 0 130 40', draw: STICK }
  if (kind === 'machine')
    return s.folds === false
      ? { box: '0 0 120 60', draw: DESKTOP }
      : { box: '0 0 150 90', draw: LAPTOP }
  return OUTLINES[kind]
}

export function PartDrawing({
  kind,
  className,
  ...shape
}: { kind: PartKind; className?: string | undefined } & Shape) {
  const held = kind === 'machine' ? HELD[shape.os ?? ''] : undefined
  if (held !== undefined)
    return (
      <svg viewBox={held.box} aria-hidden="true" className={cn('flex-none', className)}>
        {held.draw}
      </svg>
    )
  const { box, draw } = outlineOf(kind, shape)
  return (
    <svg
      viewBox={box}
      aria-hidden="true"
      className={cn(
        'flex-none fill-none stroke-faint [&_*]:[vector-effect:non-scaling-stroke]',
        className,
      )}
      strokeWidth="1.5"
    >
      {draw}
    </svg>
  )
}

const EDGE = 'fill-[#1d1d1f] stroke-[#8a8a8e] dark:fill-[#2c2c2e]'
const GLASS = 'fill-[#48484a] dark:fill-[#0f0f10]'

/** Each with no room around it, so that two stand as close as two photos. */
const HELD: Record<string, { box: string; draw: ReactNode }> = {
  watchos: {
    box: '31 13 40 74',
    draw: (
      <>
        <path d="M42 14h16l3 20H39zM39 66h22l-3 20H42z" className="fill-[#8a8a8e]" />
        <rect x="33" y="29" width="34" height="42" rx="11" strokeWidth="1" className={EDGE} />
        <rect x="37" y="33" width="26" height="34" rx="7.5" className={GLASS} />
        <rect x="67" y="42" width="2.5" height="9" rx="1.2" className="fill-[#8a8a8e]" />
      </>
    ),
  },
  ios: {
    box: '28 7 44 86',
    draw: (
      <>
        <rect x="29" y="8" width="42" height="84" rx="9" strokeWidth="1" className={EDGE} />
        <rect x="31.5" y="10.5" width="37" height="79" rx="7" className={GLASS} />
        <rect x="43.5" y="14" width="13" height="3.6" rx="1.8" className="fill-[#1d1d1f]" />
      </>
    ),
  },
  ipados: {
    box: '17 8 66 84',
    draw: (
      <>
        <rect x="18" y="9" width="64" height="82" rx="6" strokeWidth="1" className={EDGE} />
        <rect x="22" y="13" width="56" height="74" rx="3" className={GLASS} />
      </>
    ),
  },
}
