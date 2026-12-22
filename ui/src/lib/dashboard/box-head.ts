// The strip above the box's System tabs: the same head a node wears, so every
// machine on the picker reads alike. Two cached reads — the site
// export for the release and the kernel, the host snapshot for the board —
// and nothing live: what is live is on the tabs below.

export type BoxHead = {
  hostname: string
  /** "NixOS 25.11 (Xantusia)", or as much of it as the export states. */
  os: string
  kernel: string | null
  arch: string
  /** The board's vendor and model, as SMBIOS states them. */
  model: string | null
}
