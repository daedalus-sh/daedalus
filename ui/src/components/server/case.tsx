import { cn } from '../../lib/cn'
import { PartDrawing } from '../hardware/drawing'
import { useParts } from '../hardware/use-parts'

/** Where the server itself stands: in the middle of its figures, or above them. */
const MACHINE =
  'absolute top-2 left-[calc(50%-170px)] w-[340px] @max-[60rem]/page:static @max-[60rem]/page:col-span-2 @max-[60rem]/page:w-[270px] @max-[60rem]/page:justify-self-center max-rail:w-[240px]!'

/** The case it lives in: its picture, or our drawing of one. */
export function Case() {
  const parts = useParts()
  const box = parts.server('case')?.photo ?? null
  if (box !== null)
    return (
      <img
        src={box.src}
        width={box.width}
        height={box.height}
        alt="The server"
        className={cn(MACHINE, 'h-auto max-h-[304px] object-contain')}
      />
    )
  return parts.known && <PartDrawing kind="case" className={cn(MACHINE, 'h-[290px] p-4')} />
}
