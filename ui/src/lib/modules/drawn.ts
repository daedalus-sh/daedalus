import { pageFile, pageKey } from './pages'

// The tabs the gathered module pages draw (scripts/module-pages.mjs), by
// `<category>/<tab>`, with the modules that draw each. Found by file name
// alone: no page's code is loaded here, and a build whose modules bring no
// page finds none. A tab its module draws needs no row in its category's
// manifest; the rail names it from the module's own declaration (faces.ts).
//
// CLIENT-SAFE: keys only.

const DRAWN = new Map<string, string[]>()
for (const path of Object.keys(import.meta.glob('../../module-pages/*/*.page.tsx'))) {
  const file = pageFile(path)
  if (file === null) continue
  const key = pageKey(file.category, file.tab)
  DRAWN.set(key, [...(DRAWN.get(key) ?? []), file.module].sort())
}

/** The modules whose pages draw `<category>/<tab>`, sorted; empty when none does. */
export function drawnBy(category: string, tab: string): readonly string[] {
  return DRAWN.get(pageKey(category, tab)) ?? []
}
