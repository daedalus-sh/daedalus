// Generated from agent/controller-core/src/operations/ (agent/gate.sh gen). Do not edit.
import { operation } from '../lib/operation'
import type {
  ControllerLink,
  LogSource,
  ModuleManifest,
  RailBadges,
  Site,
  ThemeChoice,
} from '../lib/operation-types'

export const fetchControllerLinkFn = operation<
  undefined,
  ControllerLink
>('shell.controller_link', 'R')

export const fetchLoginShell = operation<
  undefined,
  { theme: ThemeChoice; site: Site }
>('shell.login_shell', 'R')

export const fetchPaletteFn = operation<
  undefined,
  { apps: string[]; machines: { id: string; name: string }[]; logs: LogSource[] }
>('shell.palette', 'R')

export const fetchRailBadgesFn = operation<
  undefined,
  RailBadges
>('shell.rail_badges', 'R')

export const fetchShell = operation<
  undefined,
  { theme: ThemeChoice; modules: ModuleManifest[]; site: Site; engineOverride: boolean; computer: string }
>('shell.shell', 'R')
