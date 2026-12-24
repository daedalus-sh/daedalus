import { type ReactNode, useState } from 'react'
import { Details, type LineRow, Lines } from '../../../../components/device/kit'
import { useEsc } from '../../../../components/esc'
import { PartPicture } from '../../../../components/hardware/part-picture'
import { Button } from '../../../../components/ui/button'
import { cn } from '../../../../lib/cn'
import { DASH, num } from '../../../../lib/format'
import type { Piece } from '../../../../lib/hardware/piece'

// What the parts of a computer's page are built from: a subject with its name at the left, a picture
// of the part, and its facts one a row.

/** What the system does not tell is left out, not drawn as a dash. */
const told = (r: LineRow): boolean =>
  r.code !== undefined ? r.code !== null : r.v !== DASH && r.v !== null && r.v !== ''

export function Facts({ rows }: { rows: LineRow[] }) {
  const said = rows.filter(told)
  return said.length === 0 ? null : <Lines rows={said} />
}

export const Subject = ({
  title,
  children,
  ...rest
}: {
  title: string
  note?: ReactNode
  aside?: ReactNode
  children: ReactNode
}) => (
  <Details title={title} place={`device/machine#${title}`} {...rest}>
    {children}
  </Details>
)

/** The subjects of a page, one under another. */
export const Subjects = ({ children }: { children: ReactNode }) => (
  <div className="flex flex-col">{children}</div>
)

/** What a part is: its picture, its name, and a line on it. */
export function Named({
  p,
  detail,
  large = false,
}: {
  p: Piece
  detail: ReactNode
  large?: boolean
}) {
  return (
    <div data-tall="" className="flex min-w-0 items-center gap-5 max-rail:gap-4">
      <PartPicture
        p={p}
        className={cn(
          'flex flex-none items-center justify-center rounded-xl bg-raised p-3',
          large ? 'h-40 w-52 max-rail:h-28 max-rail:w-32' : 'h-24 w-28',
        )}
      />
      <span className="flex min-w-0 flex-col">
        <b className="text-balance text-body font-semibold wrap-anywhere">{p.name}</b>
        {detail !== '' && (
          <span className="text-pretty text-ui text-muted-foreground">{detail}</span>
        )}
      </span>
    </div>
  )
}

/** A long list, folded after its first few: a press shows the rest, and one more folds it again. */
export function Folded({ rows, first = 8 }: { rows: LineRow[]; first?: number }) {
  const [open, setOpen] = useState(false)
  useEsc(open, () => setOpen(false))
  // One or two more are shown rather than hidden behind a press.
  const folds = rows.length > first + 2
  return (
    <>
      <Lines rows={open || !folds ? rows : rows.slice(0, first)} />
      {folds && (
        <Button
          variant="outline"
          size="sm"
          className="self-start"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          {open ? 'Fewer' : `All ${num(rows.length)}`}
        </Button>
      )}
    </>
  )
}
