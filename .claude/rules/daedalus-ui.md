---
paths:
  - "ui/src/components/**"
  - "ui/src/routes/**"
  - "ui/src/modules/**"
  - "ui/src/*.css"
---

# daedalus — the UI layer

Tailwind v4 + shadcn (new-york), on top of tokens a theme preset can
replace at runtime. This file is how to write a component here; the
data flow and architecture map are in `daedalus-app.md`.

## The three stylesheets

- `src/app.css` — the only one the document links. Declares the
  cascade layers and imports the other two. Read its header before
  changing anything about ordering.
- `src/theme.css` — every colour in the app, once. shadcn token names
  in OKLCH, plus `--success`/`--warning`/`--danger`/`--info`, plus the
  app's own five surfaces and inks (`bg-raised`, `bg-lifted`,
  `border-subtle`, `text-subdued`, `*-primary-dim`; its header says which
  is which).
- `src/styles.css` — what is left of the original hand-written CSS,
  imported into the `legacy` layer: element defaults (`body`, `code`,
  `a`, `h1`, `h2`), the `@keyframes` that `animate-[…]` utilities
  name. No class at all. **Nothing new goes in
  it** — a class in there would be the one rule a utility cannot
  override from the caller.

**The layer order is load-bearing**: `theme, base, legacy, components,
utilities`. `legacy` above `base` means Tailwind's preflight cannot
reset the element defaults; `legacy` below `utilities` means a utility
on an element beats them. Both directions matter.

## Writing a component

No component names a class `styles.css` defines (`scripts/dead-css.mjs`
checks). What a component looks like:

1. Utilities through `cn()` (`src/lib/cn.ts`), which lets a caller's
   `className` override the component's own. Repeated class strings
   are module-level `UPPER_CASE` constants; the shared ones live in
   `src/components/tokens.ts` (`MONO`, `FOOT`, `ROW`…), `viz/`
   (`BOARD`, `STAT`…) and a directory's `shared.tsx` (`BOARD_FOOT`,
   `SECTION_HEAD`, `GHOST_BTN`…) — reuse before re-spelling.
2. Reach for a shadcn primitive in `src/components/ui/` before
   hand-rolling: `Card` for a panel, `Chip` (`viz/stats.tsx`) for a pill, `Picker` for
   a closed list (it wraps `Select`; nothing else uses `Select`
   directly), `Field` for a form row, `Alert` (body in
   `AlertDescription`, never bare text — its grid puts bare text in a
   zero-width column). The kit holds only what something renders: a
   primitive nothing uses is deleted, and added back from shadcn
   (new-york) the day a component needs it.
3. **Every button is `Button`** (`ui/button.tsx`), whose variants carry
   the looks: `default` is the one main action of a page, a panel or a
   problem, `outline` (a plain grey fill) everything beside it, `ghost`
   has no fill at rest, `destructive` is red words on the grey fill. A
   link styled as a button is `<Button asChild>`; something that opens
   elsewhere ends in `<OutIcon />`, never a typed arrow.
4. **Use the shared behaviour, never a local copy**: `useAction`
   (`use-action.ts`) for a button that runs something, `usePoll` /
   `useLiveValue` (`poll.ts`) for a value that moves, `ArmedConfirm` /
   `TypedConfirm` for a confirm step, `Toggle` (`slider.tsx`) for a
   switch, `<Ago>` / `<Until>` / `<When>` (`ago.tsx`) for a time and
   `lib/format.ts` for every number — a time rendered from the clock
   during render is a hydration mismatch.
5. **One component per board, under 400 lines a file**
   (`src/file-size.test.ts` fails a longer one; its allowlist names the
   exceptions and why).
6. **Keep an exported API identical** when restyling. The shared
   components have many call sites; a props change turns a restyle into
   a refactor.
7. A loading skeleton borrows the real component's box constant
   (`BOARD`, `STAT_STRIP`, `TABLE`…) rather than approximating it,
   so nothing reflows when data lands.

## The look

The design system is
`docs/daedalus-1.0/phases/7-one-app/design-system.md` in the config repo;
its last section, "Rules the review added", wins. In short:

- **Simple and neutral.** One sheet beside one bar. No boxes with borders:
  a section is its title and its rows on the sheet, a thing that must stand
  out is the plain fill (`rounded-2xl bg-raised px-4.5 py-3.5`, or `Alert`),
  a list is rows with a hairline between them. A shadow is only for what
  floats (`shadow-float` on `bg-popover`).
- **Colour is a verdict.** Green, amber and red are dots, switches and the
  text of an error. Ink does the rest: `text-foreground`, then
  `text-muted-foreground`, then `text-faint` for marks nobody has to read.
- **Titles.** A place has the big one; a page inside it the second size with
  the way up over it. They come from the map, so a route draws `PlaceHead`
  or `ThingHead` (`components/place-head.tsx`) and no `h1` of its own.
- **Type** is the scale in `theme.css` (`text-axis note ui body state` and
  the titles), Host Grotesk, and Geist Mono for names, commits and logs.
  Nothing under 12.
- **Phone** is under 45rem (`max-rail:`); 45 to 62.5rem folds the bar. What
  a finger presses answers over 44.
- **Tables** are `components/table.tsx`; one-of-N controls are `Segmented`
  or `Picker`; the pages of an item are `TabBar`.
- **Explanations live in a bubble.** `FOOT` (and settings `NOTE`) carry the
  marker class `explain`; a panel hides every `.explain` inside it and its ⓘ
  shows the prose (`components/explain.tsx`). A caption with a live fact is
  `CAPTION`, which never folds.
- **Words.** What changed, Updates, Health; Server, computer, Daedalus.
  Never box, node, machine or engine in a sentence a person reads. An action
  says what happened, never "Done".

## The frame

`lib/places.ts` is the one map: four places, their items, the pages each
item holds, and the words Search finds them by. The bar, the tabs, the
titles, the phone and Search read it. A new tab of a module is filed there
(one line); one that is not falls to its category's item, so nothing is ever
unreachable. `components/shell/open.ts` says what is open at an address, and
`components/shell/` draws it. Settings feed the one apply bar
(`components/pending-apply-bar.tsx`).

## Tone is a variable, not a class

Six verdicts (`accent | ok | warn | bad | info | muted`), and every
primitive that carries one tints several parts at once — a fill, a
track, a label. So the root sets one variable and the parts read it:

```tsx
import { type Tone, toneStyle } from '../lib/tone'

<div className="…" style={toneStyle(tone)}>
  <span className="text-(--tone)">{value}</span>
  <i className="bg-(--tone) opacity-70" />
</div>
```

Never write `text-success` / `bg-warning` directly in a primitive that
takes a `tone` prop. A per-tone class would have to be one of six
literal strings for Tailwind's scanner to emit it, which is the
forty-two-rule table `lib/tone.ts` exists to delete. Fixed-meaning
colour on a component that does NOT take a tone is fine as a utility.

## Colour rules

- **Never write a hex, `rgb()` or `oklch()` outside `theme.css`.** If
  a component needs a colour the tokens do not have, the answer is a
  new token, not a literal.
- **Never use Tailwind's built-in palette** (`text-gray-400`,
  `bg-zinc-900`). Those are fixed values that ignore the theme; a
  preset swap would leave them behind. Only token-backed colours
  exist here: `background foreground card popover primary secondary
  muted accent destructive success warning danger info overlay border input
  ring chart-1..5 sidebar* raised lifted subtle subdued primary-dim`.
- Dark is the shipped default but not the only one. Anything that
  assumes a dark background — a white glow, a black shadow, an
  opacity chosen against `#0a0a0a` — is a bug in light mode. Check
  both before calling a file done.

## Icons

`lucide-react` is the set: 16 in a row or a button, 24 in the phone bar.
There is no icon set of our own; an app's or a brand's mark is its `Brand`.

## Verifying a restyle

`pnpm typecheck` and `pnpm lint` do not see a single pixel, and there
are no component tests — the suite is node-side tests over `src/lib`,
`src/core`, `src/host` and the modules' data. So the check is a browser
(the shotter command in the root `AGENTS.md`):

1. `events.json` before the pictures, always: the baseline is zero page
   errors, so any is yours.
2. Compare against a before-shot of the same page. Restyling is
   supposed to change how a page looks, so "it renders" is not the
   bar — the bar is that nothing LOST information: no dropped label,
   no collapsed column, no number that stopped being monospaced.
3. Check one data-heavy page in light mode.
