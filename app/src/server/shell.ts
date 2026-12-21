import { controllerOwned } from '../lib/controller-owned'
import type { ModuleManifest } from '../lib/modules/manifest'
import type { RailBadges } from '../lib/rail-badge'
import type { Site } from '../lib/site'
import type { ThemeChoice } from '../lib/theme'
import { readFn } from './fn'

// Everything the document shell is drawn from, in ONE round trip: the theme,
// the rail's rows, the box's identity and the engine-override notice. The
// controller serves the shell, the rail's dots, the palette and the link's
// state since 6.5.6 (agent/src/service/web/site/shell.rs): these keep their
// answers' shapes for the browser's calls.
export const fetchShell = readFn.handler(
  async (): Promise<{
    theme: ThemeChoice
    modules: ModuleManifest[]
    site: Site
    engineOverride: boolean
  }> => controllerOwned('shell.shell'),
)

/**
 * The document around /login: the palette and the identity, and no rail. A
 * sign-in operation, which stays the app's (controller-core's catalog): it
 * asks the controller for the stored theme and reads the identity itself.
 */
export const fetchLoginShell = readFn.handler(
  async ({ context }): Promise<{ theme: ThemeChoice; site: Site }> => {
    const [{ readSite }, { DEFAULT_THEME, isThemeChoice }] = await Promise.all([
      import('../host/site'),
      import('../lib/theme'),
    ])
    let theme: ThemeChoice = DEFAULT_THEME
    // The controller's store holds the theme since 6.5.6; this sign-in door
    // stays the app's, so it asks the controller (`preferences.theme`, not
    // sensitive). A login page that will not render because the controller
    // did not answer is worse than one in the default palette.
    try {
      const { theme: stored } = await (await context.ctx()).controller.call('preferences.theme')
      if (isThemeChoice(stored)) theme = stored
    } catch {
      theme = DEFAULT_THEME
    }
    return { theme, site: readSite() }
  },
)

type ControllerLink = ReturnType<import('../core/ctx').Ctx['controller']['link']>

/** How the controller link stands, for the shell's banner. */
export const fetchControllerLinkFn = readFn.handler(
  async (): Promise<ControllerLink> => controllerOwned('shell.controller_link'),
)

/** The rail's dots, by module id. Polled by the shell. */
export const fetchRailBadgesFn = readFn.handler(
  async (): Promise<RailBadges> => controllerOwned('shell.rail_badges'),
)

/** What the ⌘K palette can jump to beyond the pages the rail already knows. */
export const fetchPaletteFn = readFn.handler(
  async (): Promise<{ apps: string[]; machines: { id: string; name: string }[] }> =>
    controllerOwned('shell.palette'),
)
