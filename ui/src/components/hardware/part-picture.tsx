import { ImagePlus, Pencil, Plus, Trash2, Undo2 } from 'lucide-react'
import { Popover } from 'radix-ui'
import { useEffect, useRef, useState } from 'react'
import { cn } from '../../lib/cn'
import { namedBy, type Parts } from '../../lib/hardware/parts'
import { canBeTold, type Piece } from '../../lib/hardware/piece'
import { shrink } from '../../lib/hardware/shrink'
import { removePartFn, removePartPictureFn, savePartFn, setPartPictureFn } from '../../server/parts'
import { type Asked, AskFirst } from '../settings/ask-first'
import { ERROR_NOTE } from '../settings/shared'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
  MENU_OPENS,
} from '../ui/dropdown-menu'
import { useAction } from '../use-action'
import { PartDrawing } from './drawing'
import { NameForm } from './name-form'
import { readPartsAgain, useParts } from './use-parts'

// A part's picture, or the drawing of its kind. Pressed, it takes a picture and a name, and what is
// said here shows wherever that part does.

/** The picture alone. */
export function PartImage({ p, className }: { p: Piece; className?: string }) {
  const photo = p.part?.photo ?? null
  return photo === null ? (
    <PartDrawing
      kind={p.kind}
      {...(p.turns === undefined ? {} : { turns: p.turns })}
      {...(p.os === undefined ? {} : { os: p.os })}
      {...(p.folds === undefined ? {} : { folds: p.folds })}
      {...(p.soldered === undefined ? {} : { soldered: p.soldered })}
      className={cn('h-full max-h-24 w-full max-w-44', className)}
    />
  ) : (
    <img
      src={photo.src}
      alt=""
      width={photo.width}
      height={photo.height}
      className={cn('h-auto max-h-full w-auto max-w-full object-contain', className)}
    />
  )
}

/** What there is to do with it, said by what is there already. */
function asks(p: Piece, parts: Parts) {
  const own = p.part === null ? { said: false, picture: false } : parts.own(p.part.id)
  return {
    picture: (p.part?.photo ?? null) === null ? 'Add a picture' : 'Change the picture',
    name: p.part === null ? 'Name it' : 'Change its name',
    unpicture: own.picture ? 'Remove your picture' : null,
    unname: !own.said
      ? null
      : p.part?.id.startsWith('own-') === true
        ? 'Forget this part'
        : 'Put its name back',
  }
}

/** The part a picture is kept under: a new one when nobody knew it. */
async function keptAs(p: Piece): Promise<string> {
  if (p.part !== null) return p.part.id
  const { id } = await savePartFn({
    data: {
      id: null,
      kind: p.kind,
      name: p.name.slice(0, 80).trim(),
      detail: '',
      specs: [],
      match: namedBy(p.said),
    },
  })
  return id
}

export function PartPicture({ p, className }: { p: Piece; className?: string }) {
  const parts = useParts()
  const file = useRef<HTMLInputElement>(null)
  const { run, busy, error, clear } = useAction()
  /** The form: of this part, or of one to add to the list. */
  const [form, setForm] = useState<'this' | 'new' | null>(null)
  const [asked, setAsked] = useState<Asked | null>(null)
  const opens = useRef(false)
  // What was pressed is gone with the menu, so the picture has the focus once it is over.
  const picture = useRef<HTMLButtonElement>(null)
  const worked = useRef(false)
  useEffect(() => {
    if (worked.current && !busy && document.activeElement === document.body)
      picture.current?.focus({ preventScroll: true })
    worked.current = busy
  }, [busy])
  const write = (of: 'this' | 'new') => {
    opens.current = true
    setForm(of)
  }
  const { choose } = p
  const told = canBeTold(p)
  if (!told && choose === undefined)
    return (
      <span className={className}>
        <PartImage p={p} />
      </span>
    )
  const can = asks(p, parts)
  /** Then every place that shows it is told; also when half of it was refused, or a second press
   * would make the part twice. */
  const change = (fn: () => Promise<unknown>) =>
    run(async () => {
      try {
        await fn()
      } catch (e) {
        await readPartsAgain().catch(() => undefined)
        throw e
      }
      await readPartsAgain()
    })
  const onFile = (f: File | undefined) => {
    if (f === undefined) return
    change(async () => {
      const base64 = await shrink(f)
      await setPartPictureFn({ data: { id: await keptAs(p), base64 } })
    })
  }
  return (
    <Popover.Root open={form !== null} onOpenChange={(open) => !open && setForm(null)}>
      <input
        ref={file}
        type="file"
        accept="image/png,image/jpeg,image/webp"
        className="sr-only"
        tabIndex={-1}
        aria-hidden
        onChange={(e) => {
          onFile(e.target.files?.[0])
          e.target.value = ''
        }}
      />
      <DropdownMenu onOpenChange={(open) => open && clear()}>
        <Popover.Anchor asChild>
          <DropdownMenuTrigger asChild>
            <button
              ref={picture}
              type="button"
              disabled={busy}
              aria-busy={busy}
              aria-label={`${p.title}: ${p.name}`}
              className={cn(
                'group/part relative cursor-pointer border-0 bg-transparent p-0 text-inherit transition-colors duration-[120ms]',
                'hover:bg-lifted aria-expanded:bg-lifted disabled:cursor-default',
                className,
              )}
            >
              <PartImage p={p} {...(busy ? { className: 'opacity-50' } : {})} />
              {busy && (
                <span className="absolute inset-0 grid place-items-center">
                  <span className="rounded-full bg-popover px-2.5 py-1 text-foreground text-note shadow-float">
                    Saving
                  </span>
                </span>
              )}
              <span
                aria-hidden="true"
                className="absolute top-2 right-2 grid size-7 place-items-center rounded-full bg-popover text-foreground opacity-0 shadow-float transition-opacity duration-[120ms] group-hover/part:opacity-100 group-focus-visible/part:opacity-100 group-aria-expanded/part:opacity-100 [@media(hover:none)]:bg-transparent [@media(hover:none)]:text-faint [@media(hover:none)]:opacity-100 [@media(hover:none)]:shadow-none"
              >
                <Pencil className="size-3.5" strokeWidth={1.75} />
              </span>
            </button>
          </DropdownMenuTrigger>
        </Popover.Anchor>
        <DropdownMenuContent
          align="start"
          // The focus goes to the form, and not back to the picture, which would close it.
          onCloseAutoFocus={(e) => {
            if (opens.current) e.preventDefault()
            opens.current = false
          }}
          className="max-h-[min(26rem,var(--radix-dropdown-menu-content-available-height))] max-w-80 overflow-y-auto"
        >
          {choose !== undefined && (
            <>
              <DropdownMenuLabel className="px-2.5 text-muted-foreground">
                {choose.label}
              </DropdownMenuLabel>
              <DropdownMenuRadioGroup
                value={choose.now ?? ''}
                onValueChange={(id) => change(() => choose.set(id === '' ? null : id))}
              >
                {choose.of.map((x) => (
                  <DropdownMenuRadioItem key={x.id} value={x.id}>
                    {x.name}
                  </DropdownMenuRadioItem>
                ))}
                {choose.adds && choose.now !== null && (
                  <DropdownMenuRadioItem value="" className="text-muted-foreground">
                    Not known
                  </DropdownMenuRadioItem>
                )}
              </DropdownMenuRadioGroup>
              {choose.adds && (
                <DropdownMenuItem onSelect={() => write('new')}>
                  <Plus />
                  Another one…
                </DropdownMenuItem>
              )}
              {told && <DropdownMenuSeparator />}
            </>
          )}
          {told && (
            <>
              <DropdownMenuItem onSelect={() => file.current?.click()}>
                <ImagePlus />
                {can.picture}
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={() => write('this')}>
                <Pencil />
                {can.name}
              </DropdownMenuItem>
              {can.unpicture !== null && (
                <DropdownMenuItem
                  onSelect={() =>
                    setAsked({
                      title: 'Remove your picture?',
                      detail: `${p.name} is shown without it everywhere. To have it back, add it again.`,
                      yes: 'Remove',
                      go: () =>
                        change(() => removePartPictureFn({ data: { id: p.part?.id ?? '' } })),
                    })
                  }
                >
                  <Trash2 />
                  {can.unpicture}
                </DropdownMenuItem>
              )}
              {can.unname !== null && (
                <DropdownMenuItem
                  onSelect={() =>
                    setAsked({
                      ...(p.part?.id.startsWith('own-') === true
                        ? { title: `Forget ${p.name}?`, yes: 'Forget' }
                        : { title: 'Put its name back?', yes: 'Put it back' }),
                      detail: 'What you wrote of it goes, everywhere it is shown.',
                      go: () => change(() => removePartFn({ data: { id: p.part?.id ?? '' } })),
                    })
                  }
                >
                  <Undo2 />
                  {can.unname}
                </DropdownMenuItem>
              )}
            </>
          )}
        </DropdownMenuContent>
      </DropdownMenu>
      <Popover.Portal>
        <Popover.Content
          align="start"
          sideOffset={6}
          collisionPadding={12}
          onCloseAutoFocus={() => picture.current?.focus({ preventScroll: true })}
          aria-label={form === 'new' ? `Another ${p.title.toLowerCase()}` : can.name}
          className={cn(
            'z-[80] w-80 max-w-[calc(100vw-1.5rem)] rounded-xl bg-popover p-4 text-foreground shadow-float',
            'origin-(--radix-popover-content-transform-origin)',
            MENU_OPENS,
          )}
        >
          <NameForm
            p={p}
            fresh={form === 'new'}
            onSaved={async (id) => {
              if (form === 'new') await choose?.set(id)
              await readPartsAgain()
              setForm(null)
            }}
            onCancel={() => setForm(null)}
          />
        </Popover.Content>
      </Popover.Portal>
      <AskFirst asked={asked} onClose={() => setAsked(null)} />
      {error !== null && (
        <p role="alert" className={cn(ERROR_NOTE, 'mt-2')}>
          {error}
        </p>
      )}
    </Popover.Root>
  )
}
