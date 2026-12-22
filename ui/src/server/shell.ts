import type { ControllerLink } from '../host/controller/client'
import { controllerOwned } from '../lib/controller-owned'
import type { ModuleManifest } from '../lib/modules/manifest'
import type { RailBadges } from '../lib/rail-badge'
import type { Site } from '../lib/site'
import type { ThemeChoice } from '../lib/theme'
import { readFn } from './fn'

// Everything the document shell is drawn from, in ONE round trip: the theme,
// the rail's rows, the box's identity and the engine-override notice
// (agent/src/service/web/site/shell.rs).
export const fetchShell = readFn.handler(
  async (): Promise<{
    theme: ThemeChoice
    modules: ModuleManifest[]
    site: Site
    engineOverride: boolean
  }> => controllerOwned('shell.shell'),
)

/** The document around /login: the palette and the identity, and no rail. */
export const fetchLoginShell = readFn.handler(
  async (): Promise<{ theme: ThemeChoice; site: Site }> => controllerOwned('shell.login_shell'),
)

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
