/** The settings pages, as their address names them. */
export const SETTINGS_TABS = [
  'general',
  'people',
  'network',
  'repository',
  'machines',
  'features',
  'infrastructure',
  'accounts',
  'appearance',
  'developer',
] as const

export type SettingsTab = (typeof SETTINGS_TABS)[number]
