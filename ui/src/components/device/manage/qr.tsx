import { qrPath } from '../../../lib/phones'

/** A code to scan, dark on white in both schemes, as cameras want it. */
export function Qr({ text }: { text: string }) {
  const { size, d } = qrPath(text)
  return (
    <svg
      role="img"
      aria-label="The code to scan"
      viewBox={`0 0 ${String(size)} ${String(size)}`}
      shapeRendering="crispEdges"
      className="size-64 flex-none rounded-xl"
    >
      <rect width={size} height={size} fill="#fff" />
      <path d={d} fill="#000" />
    </svg>
  )
}
