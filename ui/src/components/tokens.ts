// The words' looks that more than one page shares, spelled once: a caption
// that is 13px on one page and 12 on the next reads as a fault.

/** The quiet reading beside a section's title. */
export const NOTE = 'text-ui text-muted-foreground'

/** A heading inside a section, between two groups of content. */
export const SUB = 'mt-3 -mb-1 text-body font-bold text-foreground'

/** A section's reading that carries a live dot. */
export const LIVE = 'inline-flex items-center gap-2 text-ui whitespace-nowrap text-muted-foreground'

/** The caption under a section's content, without its ink: a coloured one
    states its own, because two `text-*` utilities do not layer. */
export const FOOT_BASE = 'm-0 text-ui [overflow-wrap:anywhere]'

/**
 * The caption that explains: what the numbers above it mean. Folded behind
 * the section's ⓘ (`explain`, components/explain.tsx). One that carries a
 * live fact is a `CAPTION`, which stays.
 */
export const FOOT = `explain ${FOOT_BASE} max-w-[40rem] text-muted-foreground`

/** A caption that is a fact: always visible. */
export const CAPTION = `${FOOT_BASE} text-muted-foreground`

/** "There is nothing here", in the place of the rows. */
export const EMPTY = 'm-0 py-5 text-ui text-muted-foreground [overflow-wrap:anywhere]'

/** Monospace without a size, for a slot whose own rule sets one. */
export const MONO_FACE = 'font-mono tracking-[-0.01em] [overflow-wrap:anywhere]'

/** An identifier: an address, a commit, a unit. No spaces, so it breaks
    anywhere; sized in `em`, because a monospace face reads a step larger. */
export const MONO = `${MONO_FACE} text-[0.9em]`

/** The first and last time under a chart. */
export const AXIS =
  'm-0 -mt-1.5 flex justify-between gap-2.5 text-axis text-muted-foreground tabular-nums'

/* A list of named things: rows with a line between, none around. */
export const LIST = 'flex flex-col'
export const ROW =
  'flex min-h-11 min-w-0 items-center gap-3 border-border border-t py-2 text-ui first:border-t-0'
/** The name takes the slack, so the detail is pushed right without a spacer. */
export const ROW_MAIN = 'min-w-0 flex-auto truncate font-semibold text-foreground'
export const ROW_SIDE =
  'min-w-0 max-w-[60%] flex-initial truncate text-ui text-muted-foreground tabular-nums'
export const ROW_N = 'min-w-[1.4rem] text-right text-foreground tabular-nums'

/* `Input` in three places: a form, a value in the code face, a row of a table. */
export const INPUT_FORM = ''
export const INPUT_MONO = 'font-mono tracking-[-0.01em]'
export const INPUT_ROW = 'h-8 px-2.5 max-rail:h-10'

/* One of a few: the chosen one is raised. Navigation is `TabBar`, never this. */
export const SEGMENT_TRACK =
  'inline-flex max-w-full items-center rounded-[16px] border-0 bg-raised p-0.5'
export const SEGMENT_ITEM =
  'inline-flex h-7 flex-none cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-[14px] border-0 bg-transparent px-3 text-ui font-medium text-muted-foreground no-underline transition-colors duration-[120ms] hover:text-foreground hover:no-underline max-rail:h-8 [&>svg]:size-4 relative after:absolute after:inset-x-0 after:-inset-y-1.5 after:hidden max-rail:after:block'
export const SEGMENT_ITEM_ON =
  'bg-lifted-chip font-semibold text-foreground shadow-[0_0_0_0.5px_var(--rim),0_1px_2px_color-mix(in_srgb,var(--overlay)_8%,transparent)]'

/** A filled box: what stands apart from the page and is not a panel over it. */
export const BOX = 'rounded-2xl bg-raised'

/** A panel over the page, and what dims the page under it. On a phone it rises from the bottom. */
export const DIALOG_OVERLAY = 'fade-in fixed inset-0 z-[70] animate-in bg-veil duration-150'
export const DIALOG_PANEL =
  'fade-in zoom-in-[0.98] animate-in duration-150 ease-(--glide) max-rail:zoom-in-100 max-rail:slide-in-from-bottom-6 fixed top-1/2 left-1/2 z-[71] max-h-[88vh] w-[min(92vw,36rem)] -translate-x-1/2 -translate-y-1/2 overflow-y-auto rounded-2xl bg-popover p-5 text-foreground shadow-float outline-none max-rail:top-auto max-rail:bottom-0 max-rail:w-full max-rail:translate-y-0 max-rail:rounded-b-none max-rail:pb-[calc(20px+env(safe-area-inset-bottom))]'

/** The arrow of a summary that folds (its details is `group`): right when closed, down when open. */
export const FOLD_MARK =
  "[&::-webkit-details-marker]:hidden before:mr-2 before:inline-block before:size-[6px] before:flex-none before:-translate-y-px before:-rotate-45 before:border-current before:border-r-[1.5px] before:border-b-[1.5px] before:opacity-70 before:transition-transform before:duration-[120ms] before:content-[''] motion-reduce:before:transition-none group-open:before:rotate-45"
