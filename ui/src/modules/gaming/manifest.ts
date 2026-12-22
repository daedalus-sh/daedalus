import type { ModuleManifest } from '../../lib/modules/manifest'

export const manifest = {
  id: 'gaming',
  label: 'Gaming',
  lede: 'The game servers: which build each one runs, and whether the people on the sofa can still join.',
  order: 40,
  section: 'Services',
  boardSpans: [6, 6, 12],
  tabs: [
    { id: 'factorio', label: 'Factorio', probe: 'factorio-admin', nix: 'factorio' },
    // No hostname for gatus to probe; the dot is the game's own status ping.
    { id: 'minecraft', label: 'Minecraft', nix: 'minecraft', health: 'minecraft-ping' },
    // Fronts no service of the box: what the machines' agents read from the
    // League client (agent/src/node/league/), kept by core/league/.
    { id: 'league', label: 'League of Legends', boardSpans: [6, 6, 12, 12] },
    // The same, from the game's recordings (agent/src/node/aoe/), kept by core/aoe/.
    { id: 'aoe', label: 'Age of Empires', boardSpans: [12, 6, 6, 12] },
  ],
} as const satisfies ModuleManifest
