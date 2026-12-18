// `src/module-pages/`: the pages of the modules this build ships (D19,
// wave 6.6.3), each copied whole from `<module>/page/` to `<id>/`.
//
// A module's own page lives with its module: the engine's under
// `nix/modules/<id>/page/` (or `nix/stacks/<id>/page/`), a private module's under the config repo's
// `modules/<id>/page/`. The UI is built with the pages of the modules a box
// has, so they are gathered here before Vite runs, and the browser finds them
// by file name (lib/modules/pages.ts).
//
// Three builds fill it:
//   - a checkout (CI, a laptop, the throwaway check containers): this script,
//     from the engine's `nix/modules/` and `nix/stacks/` beside `app/`, and from
//     $PRIVATE_MODULES (a config repo's `modules/`) when set;
//   - the box's own image (`fleet.daedalus.source = "local"`): nix, which
//     puts the engine's and the private modules' pages in the context
//     (nix/stacks/daedalus/daedalus.nix), where no `nix/` sits beside `app/`;
//   - the published image: the image workflow runs this script before the
//     build, so it carries the engine's pages and no others.
//
// So with no `nix/modules` beside `app/` the script leaves the folder alone:
// it is inside an image build, and what is there is what nix put. Otherwise
// the folder is derived (gitignored) and rebuilt whole every run.

import { cpSync, existsSync, mkdirSync, readdirSync, rmSync } from 'node:fs'
import { join } from 'node:path'

const app = new URL('..', import.meta.url).pathname
const out = join(app, 'src/module-pages')
const engine = join(app, '../nix/modules')
const stacks = join(app, '../nix/stacks')

/** `<root>/<id>/page/` for every module under a root, by id. */
function pagesUnder(root) {
  if (root === undefined || root === '' || !existsSync(root)) return []
  return readdirSync(root, { withFileTypes: true })
    .filter((e) => e.isDirectory() && existsSync(join(root, e.name, 'page')))
    .map((e) => ({ id: e.name, dir: join(root, e.name, 'page') }))
}

if (existsSync(engine)) {
  const found = [
    ...pagesUnder(engine),
    ...pagesUnder(stacks),
    ...pagesUnder(process.env.PRIVATE_MODULES),
  ]
  const seen = new Set()
  for (const { id } of found) {
    if (seen.has(id)) throw new Error(`module-pages: two modules named ${id}`)
    seen.add(id)
  }
  rmSync(out, { recursive: true, force: true })
  mkdirSync(out, { recursive: true })
  for (const { id, dir } of found) cpSync(dir, join(out, id), { recursive: true })
}
