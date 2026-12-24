import { type ReactNode, useState } from 'react'
import { Details, type LineRow, Lines } from '../../../../components/device/kit'
import { useEsc } from '../../../../components/esc'
import { Button } from '../../../../components/ui/button'
import { DASH, num } from '../../../../lib/format'
import type { Part } from '../../../../lib/hardware/catalog'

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

/** What a part is: its picture when there is one, its name, and a line on it. */
export function Named({
  part = null,
  picture,
  name,
  detail,
  large = false,
}: {
  part?: Part | null
  /** In place of a photo there is none of. */
  picture?: ReactNode
  name: string
  detail?: ReactNode
  large?: boolean
}) {
  const photo = part?.photo ?? null
  const shown =
    photo === null ? (
      picture
    ) : (
      <img
        src={photo.src}
        alt=""
        width={photo.width}
        height={photo.height}
        className="min-h-0 min-w-0 object-contain"
      />
    )
  return (
    <div
      data-tall={shown == null ? undefined : ''}
      className="flex min-w-0 items-center gap-5 max-rail:gap-4"
    >
      {shown != null && (
        <span
          className={
            large
              ? 'grid h-40 w-52 flex-none grid-cols-1 grid-rows-1 place-items-center max-rail:h-28 max-rail:w-32 [&>*]:size-full'
              : 'grid size-20 flex-none grid-cols-1 grid-rows-1 place-items-center [&>*]:size-full'
          }
        >
          {shown}
        </span>
      )}
      <span className="flex min-w-0 flex-col">
        <b className="text-balance text-body font-semibold wrap-anywhere">{name}</b>
        {detail !== undefined && detail !== '' && (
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
